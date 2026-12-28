use super::*;

#[test]
fn a_camera_is_named_for_its_phone() {
    assert_eq!(camera_name(Some("Pixel 8")), "Pocketdesk camera (Pixel 8)");
    assert_eq!(camera_name(None), "Pocketdesk camera (phone)");
    assert_eq!(camera_name(Some("  ")), "Pocketdesk camera (phone)");
    assert_eq!(
        camera_name(Some("ab\u{202E}c\nd")),
        "Pocketdesk camera (abcd)",
        "no control or format characters"
    );
    let long = "x".repeat(100);
    assert_eq!(
        camera_name(Some(&long)).len(),
        "Pocketdesk camera ()".len() + 40
    );
}

#[test]
fn each_layout_has_its_rows_and_size() {
    assert_eq!(
        PixelFormat::Nv12.layout(1280, 720),
        (1280, 1280 * 720 * 3 / 2)
    );
    assert_eq!(PixelFormat::Yuy2.layout(1280, 720), (2560, 1280 * 720 * 2));
    assert_eq!(
        OFFERED,
        [PixelFormat::Nv12, PixelFormat::Yuy2],
        "NV12 first"
    );
}

/// A 4 by 2 NV12 picture, luma 0..8, chroma pairs (100, 200) and (101, 201).
fn tiny_nv12() -> Vec<u8> {
    let mut nv12: Vec<u8> = (0..8).collect();
    nv12.extend([100, 200, 101, 201]);
    nv12
}

#[test]
fn nv12_becomes_yuy2_pixel_pair_by_pixel_pair() {
    let nv12 = tiny_nv12();
    let mut out = vec![0u8; 16];
    assert!(PixelFormat::Yuy2.write(&nv12, 4, 2, &mut out));
    assert_eq!(
        out,
        [
            0, 100, 1, 200, 2, 101, 3, 201, // the first row
            4, 100, 5, 200, 6, 101, 7, 201, // the second shares its chroma
        ]
    );
    let mut same = vec![0u8; 12];
    assert!(PixelFormat::Nv12.write(&nv12, 4, 2, &mut same));
    assert_eq!(same, nv12);
}

#[test]
fn a_picture_of_the_wrong_size_is_not_written() {
    let nv12 = tiny_nv12();
    let mut small = vec![7u8; 15];
    assert!(!PixelFormat::Yuy2.write(&nv12, 4, 2, &mut small));
    assert!(small.iter().all(|b| *b == 7), "nothing written");
    assert!(!PixelFormat::Nv12.write(&nv12[1..], 4, 2, &mut [0u8; 12]));
    // A buffer larger than the picture takes it at its start.
    let mut large = vec![0u8; 20];
    assert!(PixelFormat::Nv12.write(&nv12, 4, 2, &mut large));
}

#[test]
fn a_camera_is_even_and_within_bounds() {
    assert_eq!(picture_size(1280, 720), Some((1280, 720)));
    assert_eq!(picture_size(1279, 721), Some((1278, 720)));
    assert_eq!(picture_size(8, 720), None);
    assert_eq!(picture_size(8192, 720), None);
    // PR #604 review N1: 1080p at most, either way round, a little over.
    assert_eq!(picture_size(1920, 1080), Some((1920, 1080)));
    assert_eq!(picture_size(1080, 1920), Some((1080, 1920)));
    assert_eq!(picture_size(1936, 1096), Some((1936, 1096)));
    assert_eq!(picture_size(1938, 1080), None);
    assert_eq!(picture_size(1920, 1100), None);
    assert_eq!(picture_size(2560, 1440), None);
    assert_eq!(picture_size(4096, 4096), None);
}

#[test]
fn the_decoder_gives_nv12_at_the_cameras_size() {
    let args = decoder_args(1280, 720, "-fps_mode").join(" ");
    assert!(args.contains("-f h264 -i pipe:0"), "{args}");
    assert!(args.contains("-vf scale=1280:720"), "{args}");
    assert!(args.ends_with("-f rawvideo -pix_fmt nv12 pipe:1"), "{args}");
    assert!(args.contains("-fps_mode passthrough"), "{args}");
}

#[test]
fn a_camera_opens_at_its_size_and_closes_at_a_bad_one() {
    let mut life = Lifecycle::default();
    let now = Instant::now();
    assert_eq!(life.frame(true, 0, now), Step::Drop, "no size yet");
    assert_eq!(life.config(1280, 720, now), Step::Open(1280, 720));
    // A new encoder at the same size: the decoder starts again.
    assert_eq!(life.config(1280, 720, now), Step::Open(1280, 720));
    assert_eq!(life.config(1920, 1080, now), Step::Open(1920, 1080));
    let later = now + CONFIG_WINDOW;
    assert_eq!(life.config(4, 4, later), Step::Close);
    assert_eq!(life.frame(true, 0, later), Step::Drop, "closed");
}

/// PR #604 review N1: a phone that says sizes over and over ends its
/// camera, rather than having it opened again each time.
#[test]
fn sizes_said_too_often_close_the_camera() {
    let mut life = Lifecycle::default();
    let now = Instant::now();
    for _ in 0..CONFIGS {
        assert_eq!(life.config(1280, 720, now), Step::Open(1280, 720));
    }
    assert_eq!(life.config(1280, 720, now), Step::Close);
    assert_eq!(life.size(), None);
    // Spread out, an encoder that restarts now and then keeps its camera.
    let mut life = Lifecycle::default();
    for i in 0..10u32 {
        let at = now + CONFIG_WINDOW * i;
        assert_eq!(life.config(1280, 720, at), Step::Open(1280, 720), "{i}");
    }
}

/// PR #604 review I2: a stopped decoder starts again after its backoff,
/// twice a minute at most; then the camera ends.
#[test]
fn a_stopped_decoder_restarts_twice_after_a_wait_then_gives_up() {
    let mut restarts = Restarts::default();
    let died = Instant::now();
    assert_eq!(restarts.ask(died, died), Restart::Wait);
    let first = died + RESTART_BACKOFF[0];
    assert_eq!(restarts.ask(died, first), Restart::Now);
    let died = first + std::time::Duration::from_millis(100);
    assert_eq!(restarts.ask(died, died + RESTART_BACKOFF[0]), Restart::Wait);
    let second = died + RESTART_BACKOFF[1];
    assert_eq!(restarts.ask(died, second), Restart::Now);
    let died = second + std::time::Duration::from_millis(100);
    assert_eq!(
        restarts.ask(died, died + RESTART_BACKOFF[1]),
        Restart::GiveUp
    );
    // A minute later the count starts again.
    let mut restarts = Restarts::default();
    let t = Instant::now();
    assert_eq!(restarts.ask(t, t + RESTART_BACKOFF[0]), Restart::Now);
    let late = t + RESTART_WINDOW + RESTART_BACKOFF[1];
    assert_eq!(restarts.ask(late, late + RESTART_BACKOFF[0]), Restart::Now);
}

#[test]
fn a_camera_decodes_from_a_keyframe_and_asks_after_a_gap() {
    let mut life = Lifecycle::default();
    let now = Instant::now();
    assert_eq!(life.config(1280, 720, now), Step::Open(1280, 720));
    assert_eq!(life.frame(false, 0, now), Step::Drop, "before a keyframe");
    assert_eq!(life.frame(true, 1, now), Step::Decode);
    assert_eq!(life.frame(false, 2, now), Step::Decode);
    // Frame 3 lost: the chain is broken until the next keyframe.
    assert_eq!(life.frame(false, 4, now), Step::DropAndAsk);
    assert_eq!(life.frame(false, 5, now), Step::Drop);
    assert_eq!(life.frame(true, 6, now), Step::Decode);
    // A frame the decoder could not take waits for a keyframe too.
    let later = now + std::time::Duration::from_secs(1);
    assert!(life.lost(later));
    assert_eq!(life.frame(false, 7, later), Step::Drop);
    assert_eq!(life.frame(true, 8, later), Step::Decode);
}

#[test]
fn a_camera_without_a_size_takes_nothing() {
    let mut camera = PhoneCamera::new("Pocketdesk camera (test)".into(), 30);
    assert!(!camera.frame(true, 0, &[0, 0, 0, 1]).unwrap());
    assert_eq!(camera.counts(), (0, 0));
    assert_eq!(camera.node_id(), None);
    assert!(camera.config(2, 2).is_err(), "too small: the cast ends");
    assert!(camera.config(4096, 4096).is_err(), "too large");
}

/// A stand-in decoder that stops at once, as a crashed `ffmpeg`.
#[cfg(unix)]
fn dying_decoder(width: usize, height: usize, latest: Arc<Latest>) -> io::Result<Decoder> {
    Decoder::spawn(
        "sh",
        &["-c".to_string(), "exit 3".to_string()],
        width,
        height,
        latest,
    )
}

/// PR #604 review I2: a decoder that stopped is collected (no zombie) and
/// seen as stopped.
#[cfg(unix)]
#[test]
fn a_stopped_decoder_is_collected_and_seen() {
    let mut decoder = dying_decoder(64, 48, Arc::default()).expect("sh starts");
    let deadline = Instant::now() + std::time::Duration::from_secs(5);
    while !decoder.dead() && Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(decoder.dead(), "seen as stopped");
    assert_eq!(decoder.feed(&[0, 0, 0, 1]), Fed::Dead);
    // Collected by `try_wait`: the exit status is ours, not a zombie's.
    assert!(matches!(decoder.child.try_wait(), Ok(Some(_))));
    drop(decoder);
}

/// PR #604 review I2: a camera whose decoder keeps stopping starts it
/// again after each wait, from a keyframe, and then gives up, the camera
/// taken away and its decoder collected.
#[cfg(unix)]
#[test]
fn a_camera_whose_decoder_keeps_stopping_restarts_then_ends() {
    let mut camera = PhoneCamera::new("Pocketdesk camera (test)".into(), 30);
    camera.start_decoder = dying_decoder;
    let t0 = Instant::now();
    assert_eq!(camera.lifecycle.config(64, 48, t0), Step::Open(64, 48));
    camera.decoder = Some(dying_decoder(64, 48, camera.latest.clone()).unwrap());
    let settle = |camera: &mut PhoneCamera| {
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        while !camera.decoder.as_mut().is_some_and(Decoder::dead) && Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    };
    let ms = std::time::Duration::from_millis;
    settle(&mut camera);
    // Found stopped: it waits its backoff, the frame dropped.
    assert!(!camera.frame_at(true, 0, &[0, 0, 0, 1], t0).unwrap());
    assert!(camera.decoder.is_none(), "collected");
    // After the wait, a new one, and a keyframe asked for.
    let t1 = t0 + RESTART_BACKOFF[0];
    assert!(camera.frame_at(true, 1, &[0, 0, 0, 1], t1).unwrap());
    assert!(camera.decoder.is_some());
    settle(&mut camera);
    let t2 = t1 + ms(100);
    assert!(!camera.frame_at(true, 2, &[0, 0, 0, 1], t2).unwrap());
    let t3 = t2 + RESTART_BACKOFF[1];
    assert!(camera.frame_at(true, 3, &[0, 0, 0, 1], t3).unwrap());
    settle(&mut camera);
    // Stopped a third time within the minute: no more restarts.
    let given_up = camera.frame_at(true, 4, &[0, 0, 0, 1], t3 + ms(100));
    assert!(given_up.is_err(), "the cast ends");
    assert!(camera.decoder.is_none());
}

/// `ffmpeg`'s H.264 of `count` 64 by 48 test pictures, one access unit a
/// picture, or `None` where there is no `ffmpeg`.
fn test_stream(count: usize) -> Option<Vec<Vec<u8>>> {
    let out = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i"])
        .arg("testsrc=size=64x48:rate=30")
        .args(["-frames:v", &count.to_string()])
        .args([
            "-c:v",
            "libx264",
            "-bf",
            "0",
            "-g",
            "30",
            "-pix_fmt",
            "yuv420p",
            "-bsf:v",
            "h264_metadata=aud=insert",
            "-f",
            "h264",
            "pipe:1",
        ])
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    // Split at each access unit delimiter.
    let data = out.stdout;
    let mut starts: Vec<usize> = data
        .windows(5)
        .enumerate()
        .filter(|(_, w)| w[..4] == [0, 0, 0, 1] && w[4] & 0x1F == 9)
        .map(|(i, _)| i)
        .collect();
    starts.push(data.len());
    Some(
        starts
            .windows(2)
            .map(|w| data[w[0]..w[1]].to_vec())
            .collect(),
    )
}

#[test]
#[ignore = "needs ffmpeg with libx264 (run on the Linux laptop with --ignored)"]
fn the_decoder_gives_a_picture_for_each_frame() {
    let units = test_stream(30).expect("needs ffmpeg with libx264");
    assert_eq!(units.len(), 30);
    let latest = Arc::new(Latest::default());
    let mut decoder = Decoder::start(64, 48, latest.clone()).expect("ffmpeg starts");
    for unit in &units {
        while decoder.feed(unit) != Fed::Queued {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
    let deadline = Instant::now() + std::time::Duration::from_secs(10);
    while latest.count() < 29 && Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    // The last may wait for the next unit's start.
    assert!(latest.count() >= 29, "decoded {}", latest.count());
    let picture = latest.take((64, 48)).expect("a picture");
    assert_eq!(picture.len(), PixelFormat::Nv12.layout(64, 48).1);
    drop(decoder);
}

/// Turned, a picture has as many bytes as before: it is told by its size.
#[test]
fn a_picture_of_the_size_before_a_turn_is_not_given() {
    let latest = Latest::default();
    latest.put((1280, 720), vec![7; PixelFormat::Nv12.layout(1280, 720).1]);
    assert!(latest.take((720, 1280)).is_none());
    assert!(latest.take((1280, 720)).is_some());
}

#[cfg(target_os = "linux")]
mod pipewire_node {
    use super::super::node::{buffers_object, format_object, pod_bytes, taken_format};
    use super::*;
    use pipewire::spa::param::video::VideoFormat;
    use pipewire::spa::pod::Pod;

    /// The offer reads back as raw video at the camera's size and rate,
    /// NV12 first then YUY2; an app that takes YUY2 gets YUY2.
    #[test]
    fn the_offer_names_nv12_and_yuy2_at_its_size_and_rate() {
        use pipewire::spa::param::format::FormatProperties;
        use pipewire::spa::pod::deserialize::PodDeserializer;
        use pipewire::spa::pod::{ChoiceValue, Value};
        use pipewire::spa::utils::{ChoiceEnum, Id};

        let bytes = pod_bytes(format_object((1280, 720), 30)).expect("a pod");
        assert!(Pod::from_bytes(&bytes).is_some());
        let (_, value) = PodDeserializer::deserialize_any_from(&bytes).expect("it reads back");
        let Value::Object(object) = value else {
            panic!("an object");
        };
        let property = |key: FormatProperties| {
            object
                .properties
                .iter()
                .find(|p| p.key == key.as_raw())
                .map(|p| p.value.clone())
                .expect("the property")
        };
        let Value::Choice(ChoiceValue::Id(choice)) = property(FormatProperties::VideoFormat) else {
            panic!("a choice of formats");
        };
        let ChoiceEnum::Enum {
            default,
            alternatives,
        } = choice.1
        else {
            panic!("an enum of formats");
        };
        assert_eq!(default, Id(VideoFormat::NV12.as_raw()), "NV12 first");
        assert_eq!(
            alternatives,
            vec![
                Id(VideoFormat::NV12.as_raw()),
                Id(VideoFormat::YUY2.as_raw())
            ]
        );
        let Value::Rectangle(size) = property(FormatProperties::VideoSize) else {
            panic!("a size");
        };
        assert_eq!((size.width, size.height), (1280, 720));
        let Value::Fraction(rate) = property(FormatProperties::VideoFramerate) else {
            panic!("a rate");
        };
        assert_eq!((rate.num, rate.denom), (30, 1));
        // What an app fixes on is read back as one of the two.
        assert_eq!(taken_format(VideoFormat::NV12), Some(PixelFormat::Nv12));
        assert_eq!(taken_format(VideoFormat::YUY2), Some(PixelFormat::Yuy2));
        assert_eq!(taken_format(VideoFormat::RGBA), None, "not offered");
        assert!(pod_bytes(buffers_object(2560, 1280 * 720 * 2)).is_some());
    }

    /// Live, against a running PipeWire (a private one: see
    /// docs/development-setup.md): the node is there while the camera is,
    /// with its name, class and role, and gone once it is dropped.
    #[test]
    #[ignore = "needs a running PipeWire"]
    fn the_node_is_there_while_the_camera_is_and_gone_after() {
        let name = "Pocketdesk camera (lifecycle test)";
        let latest = Arc::new(Latest::default());
        let node =
            super::super::node::Node::open(name, 640, 480, 30, latest).expect("PipeWire reachable");
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        while node.id().is_none() && Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let id = node.id().expect("an id");
        let dump = pw_dump();
        let ours = dump
            .iter()
            .find(|o| o["id"] == id)
            .expect("the node is listed");
        let props = &ours["info"]["props"];
        assert_eq!(props["media.class"], "Video/Source");
        assert_eq!(props["media.role"], "Camera");
        assert_eq!(props["node.description"], name);
        drop(node);
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(
            !pw_dump()
                .iter()
                .any(|o| o["id"] == id && o["info"]["props"]["node.description"] == name),
            "the node is gone"
        );
    }

    /// Live, against a running PipeWire: a node that goes though nobody
    /// took it away, as each does when PipeWire is restarted, is published
    /// again after its wait. This one is destroyed by its id.
    #[test]
    #[ignore = "needs a running PipeWire"]
    fn a_node_that_goes_by_itself_is_published_again() {
        let mut camera = PhoneCamera::new("Pocketdesk camera (gone test)".into(), 30);
        assert!(camera.config(64, 48).expect("published"));
        let published = |camera: &PhoneCamera| {
            let deadline = Instant::now() + std::time::Duration::from_secs(5);
            while camera.node_id().is_none() && Instant::now() < deadline {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            camera.node_id().expect("an id")
        };
        let id = published(&camera);
        let done = std::process::Command::new("pw-cli")
            .args(["destroy", &id.to_string()])
            .output()
            .expect("pw-cli runs");
        assert!(done.status.success());
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        while !camera.node.as_ref().unwrap().gone() && Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let now = Instant::now();
        assert!(camera.keep_published(now).is_ok());
        assert!(camera.node.is_none(), "found gone, and waited for");
        assert!(camera.keep_published(now + RESTART_BACKOFF[0]).is_ok());
        published(&camera);
        assert!(!camera.node.as_ref().unwrap().gone());
    }

    /// Live, against a running PipeWire with a session manager: a cast's
    /// H.264 goes through the camera to an app that takes `format` alone,
    /// a picture for each frame, each of that layout's size.
    fn an_app_gets_each_picture(format: PixelFormat) {
        let Some(units) = test_stream(90) else {
            panic!("needs ffmpeg with libx264");
        };
        let mut camera = PhoneCamera::new("Pocketdesk camera (frames test)".into(), 30);
        assert!(camera.config(64, 48).expect("published"), "asks a keyframe");
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        while camera.node_id().is_none() && Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let id = camera.node_id().expect("an id");
        let app = App::open(id, format);
        // The app links and takes a format before the frames come.
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        while !app.streaming() && Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(app.streaming(), "the app is linked");
        for (seq, unit) in units.iter().enumerate() {
            // An IDR slice, after a three- or four-byte start code.
            let keyframe = unit
                .windows(4)
                .any(|w| w[..3] == [0, 0, 1] && w[3] & 0x1F == 5);
            camera.frame(keyframe, seq as u64, unit).expect("decodes");
            // As a phone sends them, about 30 a second.
            std::thread::sleep(std::time::Duration::from_millis(33));
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
        let (decoded, sent) = camera.counts();
        let (frames, sizes) = app.frames();
        eprintln!("{format:?}: decoded {decoded}, sent {sent}, the app got {frames}");
        assert!(decoded >= 89, "decoded {decoded}");
        assert!(frames >= 80, "the app got {frames} of {decoded}");
        let (_, len) = format.layout(64, 48);
        assert!(
            sizes.iter().all(|s| *s == len),
            "each a whole {format:?} picture"
        );
        drop(camera);
        drop(app);
    }

    #[test]
    #[ignore = "needs a running PipeWire and session manager"]
    fn an_app_that_takes_nv12_gets_each_picture() {
        an_app_gets_each_picture(PixelFormat::Nv12);
    }

    #[test]
    #[ignore = "needs a running PipeWire and session manager"]
    fn an_app_that_takes_only_yuy2_gets_each_picture() {
        an_app_gets_each_picture(PixelFormat::Yuy2);
    }

    /// Live, for a device check: an app opens a phone's camera already
    /// published by a running server (the first "Pocketdesk camera" node
    /// `pw-dump` lists), takes `POCKETDESK_CAMERA_FORMAT` (`nv12`, the
    /// default, or `yuy2`) for `POCKETDESK_CAMERA_SECONDS` (10), and prints
    /// how many pictures came and their sizes. Counts only: no picture is
    /// kept.
    #[test]
    #[ignore = "needs a running server publishing a phone's camera"]
    fn count_a_running_phone_cameras_frames() {
        let seconds: u64 = std::env::var("POCKETDESK_CAMERA_SECONDS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(10);
        let format = match std::env::var("POCKETDESK_CAMERA_FORMAT").as_deref() {
            Ok("yuy2") => PixelFormat::Yuy2,
            _ => PixelFormat::Nv12,
        };
        let node = pw_dump()
            .into_iter()
            .find(|o| {
                o["info"]["props"]["node.description"]
                    .as_str()
                    .is_some_and(|d| d.starts_with("Pocketdesk camera"))
            })
            .expect("a published camera");
        let id = node["id"].as_u64().expect("its id") as u32;
        let app = App::open(id, format);
        std::thread::sleep(std::time::Duration::from_secs(seconds));
        let (frames, sizes) = app.frames();
        let mut distinct = sizes.clone();
        distinct.sort_unstable();
        distinct.dedup();
        eprintln!(
            "{format:?}: {frames} pictures in {seconds} s ({:.1} a second), sizes {distinct:?}",
            frames as f64 / seconds as f64
        );
        drop(app);
        assert!(frames > 0, "no pictures");
    }

    type AppState = Arc<Mutex<(bool, u64, Vec<usize>)>>;

    /// An app reading the camera: a PipeWire input stream on a thread.
    struct App {
        stop: Arc<std::sync::atomic::AtomicBool>,
        state: AppState,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl App {
        fn open(target: u32, format: PixelFormat) -> Self {
            let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let state: AppState = Arc::new(Mutex::new((false, 0u64, Vec::new())));
            let thread = {
                let (stop, state) = (stop.clone(), state.clone());
                std::thread::spawn(move || app_loop(target, format, &stop, &state))
            };
            Self {
                stop,
                state,
                thread: Some(thread),
            }
        }

        fn streaming(&self) -> bool {
            self.state.lock().unwrap().0
        }

        fn frames(&self) -> (u64, Vec<usize>) {
            let state = self.state.lock().unwrap();
            (state.1, state.2.clone())
        }
    }

    impl Drop for App {
        fn drop(&mut self) {
            self.stop.store(true, std::sync::atomic::Ordering::Release);
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }

    fn app_loop(
        target: u32,
        format: PixelFormat,
        stop: &std::sync::atomic::AtomicBool,
        state: &AppState,
    ) {
        use pipewire::spa::param::ParamType;
        use pipewire::spa::param::format::{FormatProperties, MediaSubtype, MediaType};
        use pipewire::spa::pod::{ChoiceValue, Object, Property, Value};
        use pipewire::spa::utils::{
            Choice, ChoiceEnum, ChoiceFlags, Fraction, Id, Rectangle, SpaTypes,
        };
        pipewire::init();
        let mainloop = pipewire::main_loop::MainLoopBox::new(None).unwrap();
        let context = pipewire::context::ContextBox::new(mainloop.loop_(), None).unwrap();
        let core = context.connect(None).unwrap();
        let stream = pipewire::stream::StreamBox::new(
            &core,
            "pocketdesk-camera-test-app",
            pipewire::properties::properties! {
                *pipewire::keys::MEDIA_TYPE => "Video",
                *pipewire::keys::MEDIA_CATEGORY => "Capture",
                *pipewire::keys::MEDIA_ROLE => "Camera",
            },
        )
        .unwrap();
        let _listener = stream
            .add_local_listener_with_user_data(state.clone())
            .state_changed(|_, shared, _, new| {
                shared.lock().unwrap().0 = matches!(new, pipewire::stream::StreamState::Streaming);
            })
            .process(|stream, shared| {
                if let Some(mut buffer) = stream.dequeue_buffer()
                    && let Some(data) = buffer.datas_mut().first_mut()
                {
                    let size = data.chunk().size() as usize;
                    if size > 0 {
                        let mut s = shared.lock().unwrap();
                        s.1 += 1;
                        s.2.push(size);
                    }
                }
            })
            .register()
            .unwrap();
        let raw = match format {
            PixelFormat::Nv12 => VideoFormat::NV12,
            PixelFormat::Yuy2 => VideoFormat::YUY2,
        };
        let range = |default: Rectangle| {
            Value::Choice(ChoiceValue::Rectangle(Choice(
                ChoiceFlags::empty(),
                ChoiceEnum::Range {
                    default,
                    min: Rectangle {
                        width: 1,
                        height: 1,
                    },
                    max: Rectangle {
                        width: 4096,
                        height: 4096,
                    },
                },
            )))
        };
        let rates = Value::Choice(ChoiceValue::Fraction(Choice(
            ChoiceFlags::empty(),
            ChoiceEnum::Range {
                default: Fraction { num: 30, denom: 1 },
                min: Fraction { num: 0, denom: 1 },
                max: Fraction { num: 120, denom: 1 },
            },
        )));
        let wants = Object {
            type_: SpaTypes::ObjectParamFormat.as_raw(),
            id: ParamType::EnumFormat.as_raw(),
            properties: vec![
                Property::new(
                    FormatProperties::MediaType.as_raw(),
                    Value::Id(Id(MediaType::Video.as_raw())),
                ),
                Property::new(
                    FormatProperties::MediaSubtype.as_raw(),
                    Value::Id(Id(MediaSubtype::Raw.as_raw())),
                ),
                Property::new(
                    FormatProperties::VideoFormat.as_raw(),
                    Value::Id(Id(raw.as_raw())),
                ),
                Property::new(
                    FormatProperties::VideoSize.as_raw(),
                    range(Rectangle {
                        width: 64,
                        height: 48,
                    }),
                ),
                Property::new(FormatProperties::VideoFramerate.as_raw(), rates),
            ],
        };
        let bytes = pod_bytes(wants).unwrap();
        let mut params = [Pod::from_bytes(&bytes).unwrap()];
        stream
            .connect(
                pipewire::spa::utils::Direction::Input,
                Some(target),
                pipewire::stream::StreamFlags::AUTOCONNECT
                    | pipewire::stream::StreamFlags::MAP_BUFFERS,
                &mut params,
            )
            .unwrap();
        while !stop.load(std::sync::atomic::Ordering::Acquire) {
            mainloop.loop_().iterate(pipewire::loop_::Timeout::Finite(
                std::time::Duration::from_millis(5),
            ));
        }
        let _ = stream.disconnect();
    }

    fn pw_dump() -> Vec<serde_json::Value> {
        let out = Command::new("pw-dump").output().expect("pw-dump runs");
        serde_json::from_slice(&out.stdout).expect("pw-dump's JSON")
    }
}

#[test]
fn a_size_a_full_queue_had_no_room_for_goes_before_the_next_frame() {
    let (feed, fed) = mpsc::sync_channel(1);
    let mut worker = Worker { feed, missed: None };
    let frame = |seq| Feed::Frame {
        keyframe: true,
        seq,
        data: Default::default(),
    };
    let size = |width, height| Feed::Config { width, height };
    assert!(worker.send(frame(1)));
    assert!(!worker.send(size(1280, 720)), "full");
    assert!(!worker.send(size(720, 1280)), "full");
    assert!(matches!(fed.try_recv(), Ok(Feed::Frame { seq: 1, .. })));
    // Room for the size alone: the frame is dropped, never drawn at the
    // old one.
    assert!(!worker.send(frame(2)));
    assert!(matches!(
        fed.try_recv(),
        Ok(Feed::Config {
            width: 720,
            height: 1280
        })
    ));
    assert!(worker.send(frame(3)));
    assert!(matches!(fed.try_recv(), Ok(Feed::Frame { seq: 3, .. })));
}
