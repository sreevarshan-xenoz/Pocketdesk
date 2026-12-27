//! R4 E2: phone microphone → desktop virtual microphone.
//!
//! The streaming server forwards every `InputPacket::Mic` frame it intercepts
//! (core `streamer.rs` monitor task) onto a bounded channel; this module owns
//! the receiving end. Frames carry 20 ms Opus packets (48 kHz mono). The relay
//! decodes them and puts them into PipeWire ([`crate::pw_out`]) as an
//! `Audio/Source` node named "Pocketdesk Mic": a normal microphone
//! from the desktop's point of view (meetings, recorders, `pactl
//! set-default-source`).
//!
//! Lifecycle: the start frame (`enabled`, empty payload) or the first audio
//! frame puts the microphone there; a stop frame (`!enabled`) takes it away;
//! PipeWire going (a restart) does too, and the next frame after a short
//! cooldown brings it back. The channel closing (the session's end) also
//! takes it away.

use std::io;
use std::time::{Duration, Instant};

use tokio::sync::mpsc::Receiver;
use tracing::{debug, info, warn};

use crate::pw_out::{Output, Role};
use pocketdesk_core::streaming::{AudioDecoder, InputPacket};

/// Defined in `core::streaming::audio` because the phone's encoder has to match
/// them; re-exported here so the relay reads as one file.
pub use pocketdesk_core::streaming::audio::{MIC_CHANNELS, MIC_SAMPLE_RATE};

/// Minimum spacing between attempts to put the microphone there after a
/// failure (the phone sends a frame every 20 ms: without this a missing
/// PipeWire would warn 50x/s).
const OPEN_RETRY: Duration = Duration::from_secs(5);

/// Where the decoded voice goes; dropping it takes the microphone away.
trait Mic: Send + 'static {
    fn push(&self, samples: &[f32]) -> io::Result<()>;
}

impl Mic for Output {
    fn push(&self, samples: &[f32]) -> io::Result<()> {
        Output::push(self, samples)
    }
}

/// Relay the session's mic frames into a virtual source. The device hint
/// only matters on Windows (which cable to play into).
pub async fn run_mic_relay(rx: Receiver<InputPacket>, _device: Option<String>) {
    run_mic_relay_with(|| Output::open(Role::Microphone), rx).await;
}

/// `open` puts the microphone there; it and the microphone's end wait on
/// PipeWire, so both are off the async threads.
async fn run_mic_relay_with<M: Mic>(
    open: impl Fn() -> io::Result<M> + Clone + Send + 'static,
    mut rx: Receiver<InputPacket>,
) {
    let mut mic: Option<(M, AudioDecoder)> = None;
    let mut retry_after: Option<Instant> = None;

    while let Some(packet) = rx.recv().await {
        let InputPacket::Mic { enabled, opus } = packet else {
            continue;
        };
        if !enabled {
            if let Some((gone, _)) = mic.take() {
                info!("Phone mic off — removing Pocketdesk Mic source");
                close(gone).await;
            }
            continue;
        }

        if mic.is_none() && retry_after.is_none_or(|t| Instant::now() >= t) {
            let opened = tokio::task::spawn_blocking(open.clone())
                .await
                .unwrap_or_else(|e| Err(io::Error::other(e)))
                .map_err(anyhow::Error::from)
                .and_then(|m| Ok((m, AudioDecoder::new(MIC_SAMPLE_RATE, MIC_CHANNELS)?)));
            match opened {
                Ok(opened) => {
                    info!("Phone mic on — Pocketdesk Mic source live");
                    mic = Some(opened);
                    retry_after = None;
                }
                Err(e) => {
                    warn!(error = %e, "Failed to put the phone's mic in PipeWire — muting mic path");
                    retry_after = Some(Instant::now() + OPEN_RETRY);
                }
            }
        }

        if opus.is_empty() {
            continue; // start/keep-alive frame
        }
        let Some((to, decoder)) = mic.as_mut() else {
            continue; // opening failed, on cooldown — drop the frame
        };
        let samples = match decoder.decode(&opus) {
            Ok(samples) => samples,
            Err(e) => {
                debug!(error = %e, "A mic frame was not decoded");
                continue;
            }
        };
        if let Err(e) = to.push(&samples) {
            warn!(error = %e, "Mic source lost — opening it again shortly");
            retry_after = Some(Instant::now() + OPEN_RETRY);
            if let Some((dead, _)) = mic.take() {
                close(dead).await;
            }
        }
    }

    if let Some((gone, _)) = mic.take() {
        info!("Mic session ended — removing Pocketdesk Mic source");
        close(gone).await;
    }
}

async fn close<M: Mic>(mic: M) {
    let _ = tokio::task::spawn_blocking(move || drop(mic)).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use pocketdesk_core::streaming::{AudioConfig, AudioEncoder};
    use std::sync::{Arc, Mutex};
    use tokio::sync::mpsc;

    fn mic_frame(enabled: bool, opus: Vec<u8>) -> InputPacket {
        InputPacket::Mic { enabled, opus }
    }

    fn encoded_silence_frame() -> Vec<u8> {
        let config = AudioConfig {
            sample_rate: MIC_SAMPLE_RATE,
            channels: MIC_CHANNELS,
            bitrate_bps: 32_000,
            frame_duration_ms: 20,
        };
        let mut encoder = AudioEncoder::new(config).unwrap();
        let silence = vec![0i16; config.samples_per_frame() * config.channels as usize];
        encoder.encode(&silence).unwrap().unwrap().data
    }

    /// What became of a stand-in microphone.
    #[derive(Debug, PartialEq)]
    enum Did {
        Opened,
        Heard(usize),
        Closed,
    }

    /// A microphone that notes what it is told, and fails from its
    /// `breaks_at`th packet on.
    struct Noted {
        did: Arc<Mutex<Vec<Did>>>,
        breaks_at: Option<usize>,
    }

    impl Mic for Noted {
        fn push(&self, samples: &[f32]) -> io::Result<()> {
            let mut did = self.did.lock().unwrap();
            let heard = did.iter().filter(|d| matches!(d, Did::Heard(_))).count();
            if self.breaks_at.is_some_and(|at| heard >= at) {
                return Err(io::Error::other("PipeWire has gone"));
            }
            did.push(Did::Heard(samples.len()));
            Ok(())
        }
    }

    impl Drop for Noted {
        fn drop(&mut self) {
            self.did.lock().unwrap().push(Did::Closed);
        }
    }

    /// Every frame through a relay to a [`Noted`], and what it did.
    async fn relayed(frames: Vec<InputPacket>, breaks_at: Option<usize>) -> Vec<Did> {
        let did = Arc::new(Mutex::new(Vec::new()));
        let noted = did.clone();
        let (tx, rx) = mpsc::channel(64);
        let relay = tokio::spawn(run_mic_relay_with(
            move || {
                noted.lock().unwrap().push(Did::Opened);
                Ok(Noted {
                    did: noted.clone(),
                    breaks_at,
                })
            },
            rx,
        ));
        for frame in frames {
            tx.send(frame).await.unwrap();
        }
        drop(tx);
        tokio::time::timeout(Duration::from_secs(5), relay)
            .await
            .expect("relay hangs after channel close")
            .unwrap();
        std::mem::take(&mut *did.lock().unwrap())
    }

    #[tokio::test]
    async fn the_voice_goes_to_a_mic_there_only_while_it_is_on() {
        let voice = || mic_frame(true, encoded_silence_frame());
        let did = relayed(
            vec![
                mic_frame(true, Vec::new()),
                voice(),
                // What is no Opus is skipped, and the mic stays.
                mic_frame(true, vec![0xff; 3]),
                voice(),
                mic_frame(false, Vec::new()),
                // On again, ended by the session's end.
                voice(),
            ],
            None,
        )
        .await;
        use Did::*;
        let expected = [
            Opened,
            Heard(960),
            Heard(960),
            Closed,
            Opened,
            Heard(960),
            Closed,
        ];
        assert_eq!(did, expected);
    }

    #[tokio::test]
    async fn a_mic_whose_pipewire_went_is_closed_and_not_opened_again_at_once() {
        let frames = (0..5).map(|_| mic_frame(true, encoded_silence_frame()));
        let did = relayed(frames.collect(), Some(2)).await;
        assert_eq!(
            did,
            [Did::Opened, Did::Heard(960), Did::Heard(960), Did::Closed]
        );
    }

    /// No PipeWire must not end the relay: the frames inside the cooldown are
    /// dropped, it is tried once, and the session's end still ends it.
    #[tokio::test]
    async fn relay_survives_no_pipewire() {
        let tries = Arc::new(Mutex::new(0));
        let tried = tries.clone();
        let (tx, rx) = mpsc::channel(64);
        let relay = tokio::spawn(run_mic_relay_with(
            move || {
                *tried.lock().unwrap() += 1;
                Err::<Noted, _>(io::Error::other("PipeWire is not running"))
            },
            rx,
        ));
        for _ in 0..10 {
            tx.send(mic_frame(true, encoded_silence_frame()))
                .await
                .unwrap();
        }
        tx.send(mic_frame(false, Vec::new())).await.unwrap();
        drop(tx);
        tokio::time::timeout(Duration::from_secs(5), relay)
            .await
            .expect("relay hangs after channel close")
            .unwrap();
        assert_eq!(*tries.lock().unwrap(), 1);
    }

    /// Against this machine's PipeWire: a voice sent is heard by a program
    /// that records from "Pocketdesk Mic".
    /// `cargo test -p pocketdesk-server --lib mic_live -- --ignored`
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs a running PipeWire and pw-record"]
    async fn mic_live() {
        let config = AudioConfig {
            sample_rate: MIC_SAMPLE_RATE,
            channels: MIC_CHANNELS,
            bitrate_bps: 32_000,
            frame_duration_ms: 20,
        };
        let mut encoder = AudioEncoder::new(config).unwrap();
        let (tx, rx) = mpsc::channel(64);
        let relay = tokio::spawn(run_mic_relay(rx, None));
        let speaking = tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_millis(20));
            for packet in 0..200 {
                tick.tick().await;
                let tone: Vec<i16> = (0..960)
                    .map(|i| {
                        let t = f64::from(packet * 960 + i) / 48_000.0;
                        ((t * 660.0 * std::f64::consts::TAU).sin() * 9000.0) as i16
                    })
                    .collect();
                let opus = encoder.encode(&tone).unwrap().unwrap().data;
                tx.send(mic_frame(true, opus)).await.unwrap();
            }
        });
        tokio::time::sleep(Duration::from_millis(800)).await;
        let file = std::env::temp_dir().join(format!("pocketdesk-mic-{}.wav", std::process::id()));
        let mut recorder = tokio::process::Command::new("pw-record")
            .args(["--target", "pocketdesk_mic", "--channels", "1"])
            .args(["--rate", "48000", "--format", "s16"])
            .arg(&file)
            .spawn()
            .unwrap();
        tokio::time::sleep(Duration::from_secs(2)).await;
        recorder.start_kill().unwrap();
        recorder.wait().await.unwrap();
        speaking.await.unwrap();
        relay.await.unwrap();
        let wav = std::fs::read(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
        let heard: Vec<i16> = wav[44..]
            .as_chunks()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b))
            .collect();
        let loud = heard.iter().filter(|s| s.unsigned_abs() > 4000).count();
        assert!(
            loud * 2 > heard.len(),
            "{loud} of {} samples are the voice",
            heard.len()
        );
    }
}
