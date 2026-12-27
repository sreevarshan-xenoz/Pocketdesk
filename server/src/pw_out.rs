//! Sound this server puts into PipeWire (Linux): the phone's microphone as
//! a microphone of this computer ([`crate::mic_relay`]), and another
//! device's sound on the default output ([`crate::remote_sound`]). A stream of its own rather than a helper program:
//! `pw-loopback` reads nothing it is given, and `pw-cat` takes plain samples
//! on its input only without `--raw` before PipeWire 1.4 and only with it
//! since.
//!
//! It runs on a thread with its own connection and goes with it: dropping
//! the [`Output`] takes it out of the graph, and so does the server's end.

use std::collections::VecDeque;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

use pipewire::spa;
use pipewire::spa::param::ParamType;
use pipewire::spa::param::audio::{AudioFormat, AudioInfoRaw};
use pipewire::spa::pod::{Object, Pod, Property, Value};
use pipewire::spa::utils::SpaTypes;
use pipewire::stream::{StreamFlags, StreamState};

/// The rate of everything here, as Opus decodes it.
const RATE: u32 = 48_000;

/// The frames in 20 ms, a packet's worth: what a buffer holds.
const PACKET: usize = RATE as usize / 50;

/// Sound waits for this much before it plays, at first and after it ran out,
/// so one late packet is not heard as a gap; or until as long has passed,
/// so the last of a sound does not wait for the next one.
const START: usize = 2 * PACKET;

/// The most sound kept waiting, 80 ms: past it the oldest goes, so a burst
/// after a stall does not leave it late for good.
const MOST: usize = 4 * PACKET;

/// How long PipeWire may take to answer before it is given up on.
const OPEN_WAIT: Duration = Duration::from_secs(5);

/// How often the thread looks for its stop.
const TICK: Duration = Duration::from_millis(20);

const SAMPLE: usize = std::mem::size_of::<f32>();

/// What the sound is to the rest of the desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
    /// A microphone, mono, for programs to record from.
    Microphone,
    /// Something playing on the default output, stereo.
    Speakers,
}

impl Role {
    fn channels(self) -> usize {
        match self {
            Role::Microphone => 1,
            Role::Speakers => 2,
        }
    }

    /// Its name to programs, and to people.
    fn names(self) -> (&'static str, &'static str) {
        match self {
            Role::Microphone => ("pocketdesk_mic", "Pocketdesk Mic"),
            Role::Speakers => ("pocketdesk_sound", "Pocketdesk"),
        }
    }

    fn properties(self) -> pipewire::properties::PropertiesBox {
        let (node, name) = self.names();
        match self {
            Role::Microphone => pipewire::properties::properties! {
                *pipewire::keys::MEDIA_TYPE => "Audio",
                *pipewire::keys::MEDIA_CATEGORY => "Capture",
                *pipewire::keys::MEDIA_ROLE => "Communication",
                // Not `Audio/Source/Virtual`: WirePlumber 0.4 gives a
                // stream of that class no ports, so nothing can record it.
                *pipewire::keys::MEDIA_CLASS => "Audio/Source",
                "node.virtual" => "true",
                *pipewire::keys::NODE_NAME => node,
                *pipewire::keys::NODE_NICK => name,
                *pipewire::keys::NODE_DESCRIPTION => name,
            },
            Role::Speakers => pipewire::properties::properties! {
                *pipewire::keys::MEDIA_TYPE => "Audio",
                *pipewire::keys::MEDIA_CATEGORY => "Playback",
                *pipewire::keys::MEDIA_ROLE => "Music",
                *pipewire::keys::NODE_NAME => node,
                *pipewire::keys::NODE_DESCRIPTION => name,
            },
        }
    }

    fn flags(self) -> StreamFlags {
        match self {
            // Programs connect to it; it connects to nothing.
            Role::Microphone => StreamFlags::MAP_BUFFERS | StreamFlags::RT_PROCESS,
            Role::Speakers => {
                StreamFlags::AUTOCONNECT | StreamFlags::MAP_BUFFERS | StreamFlags::RT_PROCESS
            }
        }
    }
}

/// Interleaved samples on their way out.
struct Queue {
    channels: usize,
    waiting: Mutex<Waiting>,
}

#[derive(Default)]
struct Waiting {
    samples: VecDeque<f32>,
    /// Whether enough has come to play ([`START`]), and not run out since.
    playing: bool,
    /// Frames of silence played with something waiting.
    held: usize,
}

impl Queue {
    fn new(channels: usize) -> Self {
        Self {
            channels,
            waiting: Mutex::default(),
        }
    }

    fn waiting(&self) -> std::sync::MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn push(&self, samples: &[f32]) {
        let mut waiting = self.waiting();
        waiting.samples.extend(samples);
        let over = waiting
            .samples
            .len()
            .saturating_sub(MOST * self.channels)
            .next_multiple_of(self.channels);
        waiting.samples.drain(..over);
    }

    /// Fill `out` with what comes next, and silence where there is none.
    fn pull(&self, out: &mut [u8]) {
        let mut waiting = self.waiting();
        waiting.playing |= waiting.samples.len() >= START * self.channels || waiting.held >= START;
        waiting.held = if waiting.playing || waiting.samples.is_empty() {
            0
        } else {
            waiting.held + out.len() / (self.channels * SAMPLE)
        };
        for sample in out.as_chunks_mut::<SAMPLE>().0 {
            let next = if waiting.playing {
                waiting.samples.pop_front()
            } else {
                None
            };
            waiting.playing &= next.is_some();
            sample.copy_from_slice(&next.unwrap_or(0.0).to_le_bytes());
        }
    }
}

/// Sound going into PipeWire until this is dropped.
pub(crate) struct Output {
    queue: Arc<Queue>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Output {
    /// Put a stream for `role` into PipeWire; an error when it cannot be
    /// reached. It waits for the answer, so not on an async thread.
    pub(crate) fn open(role: Role) -> io::Result<Self> {
        let queue = Arc::new(Queue::new(role.channels()));
        let stop = Arc::new(AtomicBool::new(false));
        let (opened_tx, opened_rx) = mpsc::channel::<Result<(), String>>();
        let thread = {
            let (queue, stop) = (queue.clone(), stop.clone());
            std::thread::Builder::new()
                .name("pw-sound-out".into())
                .spawn(move || {
                    if let Err(e) = run(role, &queue, &stop, &opened_tx) {
                        let _ = opened_tx.send(Err(e));
                    }
                })?
        };
        let output = Self {
            queue,
            stop,
            thread: Some(thread),
        };
        match opened_rx.recv_timeout(OPEN_WAIT) {
            Ok(Ok(())) => Ok(output),
            // Dropped, its thread stopped.
            Ok(Err(e)) => Err(io::Error::other(e)),
            Err(_) => Err(io::Error::other("PipeWire did not answer")),
        }
    }

    /// Send interleaved `samples`; an error once PipeWire has gone, when it
    /// has to be opened again.
    pub(crate) fn push(&self, samples: &[f32]) -> io::Result<()> {
        if self.gone() {
            return Err(io::Error::other("PipeWire has gone"));
        }
        self.queue.push(samples);
        Ok(())
    }

    /// Whether PipeWire has gone, and the thread with it.
    fn gone(&self) -> bool {
        self.thread.as_ref().is_none_or(|t| t.is_finished())
    }

    /// How many frames wait here, not yet played: none once PipeWire has
    /// gone, or who sends only while few wait would never [`Self::push`]
    /// again and hear of it.
    pub(crate) fn queued(&self) -> u32 {
        if self.gone() {
            return 0;
        }
        let waiting = self.queue.waiting().samples.len() / self.queue.channels;
        u32::try_from(waiting).unwrap_or(u32::MAX)
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The thread: connect, and send what is queued until stopped or PipeWire
/// goes.
fn run(
    role: Role,
    queue: &Arc<Queue>,
    stop: &AtomicBool,
    opened: &mpsc::Sender<Result<(), String>>,
) -> Result<(), String> {
    pipewire::init();
    let mainloop =
        pipewire::main_loop::MainLoopBox::new(None).map_err(|e| format!("no main loop: {e}"))?;
    let context = pipewire::context::ContextBox::new(mainloop.loop_(), None)
        .map_err(|e| format!("no context: {e}"))?;
    let core = context
        .connect(None)
        .map_err(|e| format!("PipeWire is not running: {e}"))?;
    let stream = pipewire::stream::StreamBox::new(&core, role.names().1, role.properties())
        .map_err(|e| format!("no stream: {e}"))?;
    // Only shared from here on: `process` runs on PipeWire's own thread.
    let _listener = stream
        .add_local_listener_with_user_data(queue.clone())
        .param_changed(|stream, queue, id, param| {
            if id == ParamType::Format.as_raw()
                && param.is_some()
                && let Some(buffers) = pod_bytes(buffers_object(queue.channels))
                && let Some(pod) = Pod::from_bytes(&buffers)
            {
                let _ = stream.update_params(&mut [pod]);
            }
        })
        .process(|stream, queue| fill(stream, queue))
        .register()
        .map_err(|e| format!("no listener: {e}"))?;
    let format = pod_bytes(format_object(role.channels())).ok_or("the format would not build")?;
    let mut params = [Pod::from_bytes(&format).ok_or("the format is not a pod")?];
    stream
        .connect(
            spa::utils::Direction::Output,
            None,
            role.flags(),
            &mut params,
        )
        .map_err(|e| format!("it would not connect: {e}"))?;
    let mut said = false;
    while !stop.load(Ordering::Acquire) {
        mainloop
            .loop_()
            .iterate(pipewire::loop_::Timeout::Finite(TICK));
        match stream.state() {
            StreamState::Error(e) => return Err(e),
            StreamState::Unconnected => return Err("PipeWire has gone".to_string()),
            StreamState::Connecting => {}
            // It is in the graph.
            StreamState::Paused | StreamState::Streaming => {
                if !std::mem::replace(&mut said, true) {
                    let _ = opened.send(Ok(()));
                }
            }
        }
    }
    let _ = stream.disconnect();
    Ok(())
}

/// The next buffer's worth.
fn fill(stream: &pipewire::stream::Stream, queue: &Queue) {
    let Some(mut buffer) = stream.dequeue_buffer() else {
        return;
    };
    let Some(data) = buffer.datas_mut().first_mut() else {
        return;
    };
    let stride = queue.channels * SAMPLE;
    let filled = data.data().map_or(0, |out| {
        let len = (out.len() / stride).min(PACKET) * stride;
        queue.pull(&mut out[..len]);
        len
    });
    let chunk = data.chunk_mut();
    *chunk.offset_mut() = 0;
    *chunk.stride_mut() = i32::try_from(stride).unwrap_or(0);
    *chunk.size_mut() = u32::try_from(filled).unwrap_or(0);
}

/// The one format offered: interleaved 32-bit float at [`RATE`].
fn format_object(channels: usize) -> Object {
    let mut info = AudioInfoRaw::new();
    info.set_format(AudioFormat::F32LE);
    info.set_rate(RATE);
    info.set_channels(u32::try_from(channels).unwrap_or(1));
    let mut position = [0; spa::param::audio::MAX_CHANNELS];
    if channels == 1 {
        position[0] = spa::sys::SPA_AUDIO_CHANNEL_MONO;
    } else {
        position[0] = spa::sys::SPA_AUDIO_CHANNEL_FL;
        position[1] = spa::sys::SPA_AUDIO_CHANNEL_FR;
    }
    info.set_position(position);
    Object {
        type_: SpaTypes::ObjectParamFormat.as_raw(),
        id: ParamType::EnumFormat.as_raw(),
        properties: info.into(),
    }
}

/// Buffers of one packet each: PipeWire asks again for as many as a cycle
/// takes, and none holds more sound back than that.
fn buffers_object(channels: usize) -> Object {
    let int = |n: usize| Value::Int(i32::try_from(n).unwrap_or(i32::MAX));
    let stride = channels * SAMPLE;
    Object {
        type_: SpaTypes::ObjectParamBuffers.as_raw(),
        id: ParamType::Buffers.as_raw(),
        properties: vec![
            Property::new(spa::sys::SPA_PARAM_BUFFERS_blocks, Value::Int(1)),
            Property::new(spa::sys::SPA_PARAM_BUFFERS_size, int(PACKET * stride)),
            Property::new(spa::sys::SPA_PARAM_BUFFERS_stride, int(stride)),
        ],
    }
}

fn pod_bytes(object: Object) -> Option<Vec<u8>> {
    pipewire::spa::pod::serialize::PodSerializer::serialize(
        io::Cursor::new(Vec::new()),
        &Value::Object(object),
    )
    .ok()
    .map(|(cursor, _)| cursor.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pulled(queue: &Queue, frames: usize) -> Vec<f32> {
        let mut out = vec![0xff; frames * queue.channels * SAMPLE];
        queue.pull(&mut out);
        out.as_chunks()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect()
    }

    #[test]
    fn sound_waits_for_two_packets_then_plays_in_order() {
        let queue = Queue::new(1);
        let sound: Vec<f32> = (1..=2 * PACKET).map(|n| n as f32).collect();
        queue.push(&sound[..PACKET]);
        assert_eq!(pulled(&queue, 10), [0.0; 10], "one packet: not yet");
        queue.push(&sound[PACKET..]);
        // Whatever a cycle asks for, nothing is lost or said twice.
        let mut heard = pulled(&queue, 1024);
        heard.extend(pulled(&queue, 2 * PACKET - 1024));
        assert_eq!(heard, sound);
    }

    #[test]
    fn sound_that_runs_out_is_silence_until_two_packets_wait_again() {
        let queue = Queue::new(2);
        queue.push(&vec![0.5; START * 2]);
        let heard = pulled(&queue, START + 100);
        assert!(heard[..START * 2].iter().all(|s| *s == 0.5));
        assert!(heard[START * 2..].iter().all(|s| *s == 0.0));
        queue.push(&vec![0.5; PACKET * 2]);
        assert_eq!(pulled(&queue, 1), [0.0, 0.0]);
        queue.push(&vec![0.5; PACKET * 2]);
        assert_eq!(pulled(&queue, 1), [0.5, 0.5]);
    }

    #[test]
    fn the_last_of_a_sound_is_played_with_nothing_after_it() {
        let queue = Queue::new(1);
        queue.push(&[0.5; PACKET]);
        assert!(pulled(&queue, START).iter().all(|s| *s == 0.0));
        assert!(pulled(&queue, PACKET).iter().all(|s| *s == 0.5));
        assert_eq!(pulled(&queue, 1), [0.0]);
        assert!(queue.waiting().samples.is_empty());
    }

    #[test]
    fn nothing_waits_at_an_output_whose_pipewire_has_gone() {
        let (end, ended) = mpsc::channel::<()>();
        let output = Output {
            queue: Arc::new(Queue::new(2)),
            stop: Arc::default(),
            thread: Some(std::thread::spawn(move || {
                let _ = ended.recv();
            })),
        };
        output.push(&[0.5; 3 * PACKET * 2]).unwrap();
        assert_eq!(output.queued(), 3 * PACKET as u32);
        drop(end);
        while !output.gone() {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(output.queued(), 0, "so the next packet is sent");
        assert!(output.push(&[0.5; 2]).is_err(), "and says it has gone");
    }

    /// No program is recording, or the output stalled: what is heard next is
    /// the newest, at most 80 ms of it, its channels still in their places.
    #[test]
    fn only_the_newest_sound_is_kept() {
        let queue = Queue::new(2);
        for packet in 0..50 {
            queue.push(&[packet as f32, -(packet as f32)].repeat(PACKET));
        }
        let heard = pulled(&queue, MOST);
        assert_eq!(heard[..2], [46.0, -46.0]);
        assert_eq!(heard[heard.len() - 2..], [49.0, -49.0]);
        assert_eq!(pulled(&queue, 1), [0.0, 0.0]);
    }
}
