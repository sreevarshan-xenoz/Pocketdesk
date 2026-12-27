//! PipeWire audio loopback capture for system audio streaming.
//!
//! Captures the system audio output (what you hear) via PipeWire's audio
//! loopback interface and provides PCM frames for Opus encoding.
//!
//! The implementation creates a PipeWire audio stream that connects to the
//! default audio sink as a loopback, receiving the mixed system audio.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use pipewire::stream::StreamFlags;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tracing::{debug, error, info};

use super::audio_capture::PcmBuffer;

/// Spawn the PipeWire capture thread; it runs until `cancel` fires.
pub(super) fn spawn_capture_thread(
    sample_rate: u32,
    channels: u16,
    frame_duration_ms: u32,
    pcm_tx: mpsc::Sender<PcmBuffer>,
    cancel: CancellationToken,
) -> Result<()> {
    let pw_cancel = cancel;
    std::thread::Builder::new()
        .name("pipewire-audio-capture".into())
        .spawn(move || {
            if let Err(e) = run_pipewire_audio_capture(
                sample_rate,
                channels,
                frame_duration_ms,
                pcm_tx,
                pw_cancel,
            ) {
                error!("PipeWire audio capture thread exited with error: {e}");
            } else {
                info!("PipeWire audio capture thread exited normally");
            }
        })
        .context("Failed to spawn PipeWire audio capture thread")?;

    Ok(())
}

/// Run the PipeWire audio capture loop in a dedicated thread.
fn run_pipewire_audio_capture(
    sample_rate: u32,
    channels: u16,
    frame_duration_ms: u32,
    pcm_tx: mpsc::Sender<PcmBuffer>,
    cancel: CancellationToken,
) -> Result<()> {
    info!("PipeWire audio capture thread started");

    pipewire::init();

    let mainloop = pipewire::main_loop::MainLoopBox::new(None)
        .context("Failed to create PipeWire main loop")?;

    let context = pipewire::context::ContextBox::new(mainloop.loop_(), None)
        .context("Failed to create PipeWire context")?;

    let core = context
        .connect(None)
        .context("Failed to connect to PipeWire daemon")?;

    // Stream properties for audio loopback capture.
    // Using Audio/Sink as the media type with the loopback flag captures
    // the system audio output (what you hear).
    let stream_props = pipewire::properties::properties! {
        *pipewire::keys::MEDIA_TYPE => "Audio",
        *pipewire::keys::MEDIA_CATEGORY => "Capture",
        *pipewire::keys::MEDIA_ROLE => "Music",
        *pipewire::keys::NODE_NAME => "pocketdesk-audio-capture",
        *pipewire::keys::STREAM_CAPTURE_SINK => "true",
    };

    let stream = pipewire::stream::StreamBox::new(&core, "pocketdesk-audio-capture", stream_props)
        .context("Failed to create PipeWire audio stream")?;

    let frame_samples =
        (sample_rate as usize * frame_duration_ms as usize) / 1000 * channels as usize;
    let frame_count = AtomicU64::new(0);
    let has_audio = AtomicBool::new(false);

    let user_data = AudioStreamData {
        pcm_tx,
        cancel: cancel.clone(),
        sample_rate,
        channels,
        framer: Framer::new(frame_samples),
        frame_count: &frame_count,
        has_audio: &has_audio,
    };

    let _listener = stream
        .add_local_listener_with_user_data(user_data)
        .process(|stream, ud| {
            on_audio_process(stream, ud);
        })
        .register()
        .context("Failed to register audio stream listener")?;

    // The format the process callback reads: interleaved S16LE at the
    // caller's rate and channels, which PipeWire converts the sink's sound
    // to. With no format offered, nothing tells PipeWire what this stream
    // takes, and a sink running in float would be read as noise.
    let format = s16_format(sample_rate, channels)?;
    let mut params = [
        libspa::pod::Pod::from_bytes(&format).context("The audio capture format is not a pod")?
    ];
    stream
        .connect(
            libspa::utils::Direction::Input,
            None,
            StreamFlags::AUTOCONNECT | StreamFlags::MAP_BUFFERS,
            &mut params,
        )
        .context("Failed to connect audio stream")?;

    stream
        .set_active(true)
        .context("Failed to activate audio stream")?;

    info!("PipeWire audio stream connected and active");

    loop {
        mainloop
            .loop_()
            .iterate(pipewire::loop_::Timeout::Finite(Duration::from_millis(
                frame_duration_ms as u64,
            )));
        if cancel.is_cancelled() {
            info!("Cancellation received, exiting PipeWire audio main loop");
            break;
        }
    }

    let _ = stream.set_active(false);
    let _ = stream.disconnect();

    info!("PipeWire audio capture thread shut down");
    Ok(())
}

/// An `EnumFormat` pod of one format: raw interleaved S16LE at
/// `sample_rate` Hz, `channels` of them (two: front left and right).
fn s16_format(sample_rate: u32, channels: u16) -> Result<Vec<u8>> {
    let mut info = libspa::param::audio::AudioInfoRaw::new();
    info.set_format(libspa::param::audio::AudioFormat::S16LE);
    info.set_rate(sample_rate);
    info.set_channels(u32::from(channels));
    if channels == 2 {
        let mut position = [0u32; libspa::param::audio::MAX_CHANNELS];
        position[0] = libspa::sys::SPA_AUDIO_CHANNEL_FL;
        position[1] = libspa::sys::SPA_AUDIO_CHANNEL_FR;
        info.set_position(position);
    }
    let object = libspa::pod::Object {
        type_: libspa::utils::SpaTypes::ObjectParamFormat.as_raw(),
        id: libspa::param::ParamType::EnumFormat.as_raw(),
        properties: info.into(),
    };
    let (cursor, _) = libspa::pod::serialize::PodSerializer::serialize(
        std::io::Cursor::new(Vec::new()),
        &libspa::pod::Value::Object(object),
    )
    .map_err(|e| anyhow::anyhow!("The audio capture format did not serialize: {e:?}"))?;
    Ok(cursor.into_inner())
}

/// User data for the PipeWire audio stream callbacks.
struct AudioStreamData<'a> {
    pcm_tx: mpsc::Sender<PcmBuffer>,
    cancel: CancellationToken,
    sample_rate: u32,
    channels: u16,
    framer: Framer,
    frame_count: &'a AtomicU64,
    has_audio: &'a AtomicBool,
}

/// Handle the process callback — dequeue audio buffers and send PCM data.
fn on_audio_process(stream: &pipewire::stream::Stream, ud: &mut AudioStreamData) {
    let mut buffer = match stream.dequeue_buffer() {
        Some(b) => b,
        None => return,
    };

    let datas = buffer.datas_mut();
    if datas.is_empty() {
        return;
    }

    let data = &mut datas[0];

    let (size, _stride) = {
        let chunk = data.chunk();
        (chunk.size() as usize, chunk.stride())
    };

    if size == 0 {
        return;
    }

    let Some(data_slice) = data.data() else {
        return;
    };

    if data_slice.is_empty() {
        return;
    }

    // PipeWire gives us interleaved s16 samples.
    // Cap the read to the actual available data length.
    let byte_count = size.min(data_slice.len());
    // Ensure we read an even number of bytes (each sample is 2 bytes).
    let byte_count = byte_count & !1;
    let pcm_data: Vec<i16> = data_slice[..byte_count]
        .chunks(2)
        .map(|chunk| i16::from_ne_bytes([chunk[0], chunk[1]]))
        .collect();

    let count = ud.frame_count.fetch_add(1, Ordering::Relaxed);
    if count == 0 && !pcm_data.is_empty() {
        ud.has_audio.store(true, Ordering::Relaxed);
        info!("First audio frame captured: {} samples", pcm_data.len());
    }

    for data in ud.framer.push(&pcm_data) {
        let buffer = PcmBuffer {
            data,
            sample_rate: ud.sample_rate,
            channels: ud.channels,
            timestamp: Instant::now(),
        };
        if ud.pcm_tx.blocking_send(buffer).is_err() {
            debug!("PCM channel closed, cancelling audio capture");
            ud.cancel.cancel();
            return;
        }
    }
}

/// Cuts PipeWire's blocks into whole frames. A block is as long as the audio
/// graph's cycle (1024 samples a channel by default, up to 8192 with some
/// players), and Opus takes only a whole frame (960 for 20 ms), refusing
/// anything else.
struct Framer {
    /// Samples in a frame, every channel's.
    frame: usize,
    /// What has come and does not fill a frame yet.
    pending: Vec<i16>,
}

impl Framer {
    fn new(frame: usize) -> Self {
        Self {
            frame: frame.max(1),
            pending: Vec::new(),
        }
    }

    /// Take a block; every frame it completes, in order.
    fn push(&mut self, block: &[i16]) -> Vec<Vec<i16>> {
        self.pending.extend_from_slice(block);
        let whole = self.pending.len() / self.frame * self.frame;
        let frames = self.pending[..whole]
            .chunks_exact(self.frame)
            .map(<[i16]>::to_vec)
            .collect();
        self.pending.drain(..whole);
        frames
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_of_any_length_become_whole_frames_with_nothing_lost() {
        for block in [512, 1024, 1920, 2048, 16384] {
            let sound: Vec<i16> = (0..32768u32).map(|n| (n % 30000) as i16).collect();
            let mut framer = Framer::new(1920);
            let frames: Vec<Vec<i16>> = sound
                .chunks(block)
                .flat_map(|block| framer.push(block))
                .collect();
            assert_eq!(frames.len(), sound.len() / 1920, "blocks of {block}");
            assert!(frames.iter().all(|frame| frame.len() == 1920));
            let mut back = frames.concat();
            back.extend(&framer.pending);
            assert_eq!(back, sound, "blocks of {block}");
        }
    }

    /// PipeWire's usual block is 1024 samples a channel, which Opus refuses.
    #[cfg(feature = "opus")]
    #[test]
    fn opus_takes_every_frame_of_pipewires_usual_block() {
        let config = crate::streaming::audio::AudioConfig {
            sample_rate: 48000,
            channels: 2,
            bitrate_bps: 64_000,
            frame_duration_ms: 20,
        };
        let mut encoder = crate::streaming::audio::AudioEncoder::new(config).unwrap();
        let block = vec![100i16; 2048];
        assert!(encoder.encode(&block).is_err(), "a block as it comes");
        let mut framer = Framer::new(1920);
        let frames: Vec<_> = (0..15).flat_map(|_| framer.push(&block)).collect();
        assert_eq!(frames.len(), 16);
        for frame in frames {
            assert!(encoder.encode(&frame).unwrap().is_some());
        }
    }
}
