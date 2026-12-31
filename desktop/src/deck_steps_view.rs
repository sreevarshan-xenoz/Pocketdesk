//! The steps of a deck button in Settings: their text, and a Record button
//! that writes it from what the keyboard and mouse do. The server's program
//! listens (`pocketdesk record-steps`), and only while this runs it.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText};
use pocketdesk_core::local::deck_steps::STOP_WORDS;
use serde_json::Value;

/// From the click on Record until it listens: time to go to the program.
const COUNTDOWN: Duration = Duration::from_secs(3);

/// What the recording program said.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Said {
    /// It listens; whether it can keep clicks.
    Listening {
        places: bool,
    },
    Failed(String),
    Done(Made),
}

/// What it wrote.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Made {
    steps: String,
    left_out: u64,
    full: bool,
}

/// One line of its output.
fn said(line: &str) -> Option<Said> {
    let line: Value = serde_json::from_str(line).ok()?;
    if let Some(why) = line["failed"].as_str() {
        return Some(Said::Failed(why.to_string()));
    }
    if line["recording"] == true {
        let places = line["places"] == true;
        return Some(Said::Listening { places });
    }
    Some(Said::Done(Made {
        steps: line["steps"].as_str()?.to_string(),
        left_out: line["left_out"].as_u64().unwrap_or(0),
        full: line["full"] == true,
    }))
}

/// What to say about a finished recording.
fn words_for(made: &Made, places: bool) -> String {
    let mut words = if made.steps.is_empty() {
        "Nothing was recorded.".to_string()
    } else {
        "Recorded. Read it through, then Save.".to_string()
    };
    if made.full {
        words.push_str(" It was too long, and its end is missing.");
    }
    if made.left_out > 0 {
        words.push_str(&if places {
            format!(" {} keys could not be kept.", made.left_out)
        } else {
            format!(
                " {} clicks or keys could not be kept: this desktop does not say where the pointer is.",
                made.left_out
            )
        });
    }
    words
}

enum State {
    /// It starts then.
    Soon(Instant),
    Running {
        child: Child,
        /// Closed to stop it.
        input: Option<ChildStdin>,
        lines: Receiver<Said>,
        /// Once it listens: whether it can keep clicks.
        places: Option<bool>,
    },
}

/// A button's recording, as its row shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown {
    Idle,
    Soon(Duration),
    Running { places: Option<bool> },
}

/// The recording for one button.
struct Recording {
    button: usize,
    state: State,
}

impl Drop for Recording {
    fn drop(&mut self) {
        if let State::Running { child, input, .. } = &mut self.state {
            // It ends as its input closes; its end is waited for elsewhere.
            input.take();
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn start() -> Result<State, String> {
    let program = crate::restart::server_exe_beside_app()
        .unwrap_or_else(|| crate::restart::server_file_name().into());
    let mut child = crate::restart::quiet(program)
        .arg("record-steps")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Recording did not start: {e}"))?;
    let (tx, lines) = mpsc::channel();
    let out = child.stdout.take();
    let input = child.stdin.take();
    std::thread::spawn(move || {
        for line in out
            .into_iter()
            .flat_map(|out| BufReader::new(out).lines().map_while(Result::ok))
        {
            if let Some(said) = said(&line)
                && tx.send(said).is_err()
            {
                return;
            }
        }
    });
    Ok(State::Running {
        child,
        input,
        lines,
        places: None,
    })
}

/// The recording of the deck's steps, and what the last one said.
#[derive(Default)]
pub struct StepsUi {
    recording: Option<Recording>,
    said: Option<(usize, String)>,
}

impl StepsUi {
    /// The button at `index` is gone, and those after it moved up.
    pub fn removed(&mut self, index: usize) {
        let moved = |button: usize| (button != index).then(|| button - usize::from(button > index));
        self.recording = self.recording.take().and_then(|mut recording| {
            recording.button = moved(recording.button)?;
            Some(recording)
        });
        self.said = self
            .said
            .take()
            .and_then(|(button, words)| Some((moved(button)?, words)));
    }

    /// Go on with the recording: start it, and take what it made.
    fn step(&mut self, index: usize, steps: &mut String) {
        let Some(recording) = self.recording.as_mut().filter(|r| r.button == index) else {
            return;
        };
        let end = match &mut recording.state {
            State::Soon(at) if Instant::now() < *at => return,
            State::Soon(_) => match start() {
                Ok(state) => {
                    recording.state = state;
                    return;
                }
                Err(why) => why,
            },
            State::Running { lines, places, .. } => match lines.try_recv() {
                Ok(Said::Listening { places: some }) => {
                    *places = Some(some);
                    return;
                }
                Ok(Said::Failed(why)) => why,
                Ok(Said::Done(made)) => {
                    let words = words_for(&made, places.unwrap_or(true));
                    if !made.steps.is_empty() {
                        *steps = made.steps;
                    }
                    words
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    "Recording ended without an answer. Is the server program the same version?"
                        .to_string()
                }
            },
        };
        self.recording = None;
        self.said = Some((index, end));
    }

    /// How the button at `index` stands.
    fn shown(&self, index: usize) -> Shown {
        match self.recording.as_ref().filter(|r| r.button == index) {
            None => Shown::Idle,
            Some(Recording { state, .. }) => match state {
                State::Soon(at) => Shown::Soon(at.saturating_duration_since(Instant::now())),
                State::Running { places, .. } => Shown::Running { places: *places },
            },
        }
    }

    /// The text of the steps of the button at `index`, and its recording.
    pub fn show(&mut self, ui: &mut egui::Ui, index: usize, steps: &mut String) {
        self.step(index, steps);
        ui.vertical(|ui| {
            let shown = self.shown(index);
            let lines = steps.lines().count().clamp(3, 12);
            ui.add_enabled(
                shown == Shown::Idle,
                crate::widgets::lines(steps)
                    .code_editor()
                    .desired_width(420.0)
                    .desired_rows(lines)
                    .hint_text("keys ctrl+s\nwait 1\nclick left 50 20"),
            );
            ui.horizontal_wrapped(|ui| match shown {
                Shown::Idle => {
                    let words = if steps.trim().is_empty() {
                        "Record"
                    } else {
                        "Record again"
                    };
                    let free = self.recording.is_none();
                    if ui.add_enabled(free, egui::Button::new(words)).clicked() {
                        self.said = None;
                        self.recording = Some(Recording {
                            button: index,
                            state: State::Soon(Instant::now() + COUNTDOWN),
                        });
                    }
                    match self.said.as_ref().filter(|(i, _)| *i == index) {
                        Some((_, said)) => ui.label(said),
                        None => ui.label(
                            RichText::new(
                                "Type no password while recording: steps are kept as plain text.",
                            )
                            .small()
                            .weak(),
                        ),
                    };
                }
                Shown::Soon(left) => {
                    if ui.button("Cancel").clicked() {
                        self.recording = None;
                    }
                    ui.label(format!(
                        "Recording starts in {}. Go to the program you want to use.",
                        left.as_secs() + 1
                    ));
                }
                Shown::Running { places } => {
                    if ui.button("Stop").clicked()
                        && let Some(Recording {
                            state: State::Running { input, .. },
                            ..
                        }) = self.recording.as_mut()
                        && let Some(mut input) = input.take()
                    {
                        // Closing it says the same, should this fail.
                        let _ = input.write_all(b"stop\n");
                    }
                    ui.label(RichText::new("Recording.").strong());
                    ui.label(format!("Stop here, or with {STOP_WORDS}."));
                    if places == Some(false) {
                        ui.label(
                            "This desktop does not say where the pointer is: only keys are kept.",
                        );
                    }
                }
            });
            if self.recording.is_some() {
                ui.ctx().request_repaint_after(Duration::from_millis(100));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_recording_says_reads() {
        assert_eq!(
            said(r#"{"recording":true,"places":false}"#),
            Some(Said::Listening { places: false })
        );
        assert_eq!(
            said(r#"{"failed":"no keyboard"}"#),
            Some(Said::Failed("no keyboard".into()))
        );
        assert_eq!(
            said(r#"{"steps":"keys a\n","left_out":2,"full":false}"#),
            Some(Said::Done(Made {
                steps: "keys a\n".into(),
                left_out: 2,
                full: false
            }))
        );
        assert_eq!(said("a log line"), None);
        assert_eq!(said("{}"), None);
    }

    #[test]
    fn what_was_left_out_is_said() {
        let made = |steps: &str, left_out, full| Made {
            steps: steps.into(),
            left_out,
            full,
        };
        assert!(words_for(&made("", 0, false), true).starts_with("Nothing"));
        let plain = words_for(&made("keys a", 0, false), true);
        assert!(plain.starts_with("Recorded") && !plain.contains("not be kept"));
        assert!(words_for(&made("keys a", 3, false), false).contains("3 clicks"));
        assert!(words_for(&made("keys a", 1, true), true).contains("end is missing"));
    }

    #[test]
    fn a_recording_stays_with_its_button_as_others_go() {
        let mut ui = StepsUi {
            recording: Some(Recording {
                button: 2,
                state: State::Soon(Instant::now() + COUNTDOWN),
            }),
            said: Some((1, "Recorded.".into())),
        };
        ui.removed(0);
        assert_eq!(ui.recording.as_ref().map(|r| r.button), Some(1));
        assert_eq!(ui.said.as_ref().map(|s| s.0), Some(0));
        ui.removed(1);
        assert!(ui.recording.is_none(), "its button went");
        assert!(ui.said.is_some());
    }

    #[test]
    fn what_was_made_is_put_in_the_box_and_nothing_made_leaves_it() {
        let (tx, lines) = mpsc::channel();
        let running = |lines| {
            // Any program that ends at once stands in for the recorder.
            let child = std::process::Command::new(std::env::current_exe().unwrap())
                .arg("--list")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            StepsUi {
                recording: Some(Recording {
                    button: 0,
                    state: State::Running {
                        child,
                        input: None,
                        lines,
                        places: None,
                    },
                }),
                said: None,
            }
        };
        let mut ui = running(lines);
        let mut steps = "keys b".to_string();
        tx.send(Said::Listening { places: true }).unwrap();
        ui.step(0, &mut steps);
        assert!(ui.recording.is_some());
        ui.step(1, &mut steps);
        tx.send(Said::Done(Made {
            steps: "keys a\n".into(),
            ..Default::default()
        }))
        .unwrap();
        ui.step(0, &mut steps);
        assert_eq!(steps, "keys a\n");
        assert!(ui.recording.is_none());
        let (tx, lines) = mpsc::channel();
        let mut ui = running(lines);
        tx.send(Said::Done(Made::default())).unwrap();
        ui.step(0, &mut steps);
        assert_eq!(steps, "keys a\n");
        assert!(ui.said.unwrap().1.starts_with("Nothing"));
    }
}
