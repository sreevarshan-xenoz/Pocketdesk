use super::secure::sender::Sender;
use super::*;

const NAME: &str = "Test Phone";

/// The phone's side, as far as its first list.
struct Phone {
    frames: Frames<tokio::io::DuplexStream>,
    pin: String,
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pd-qshare-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("into")).unwrap();
    dir
}

fn desk(dir: &Path) -> Desk {
    Desk {
        state: dir.to_path_buf(),
        into: dir.join("into"),
    }
}

/// This computer taking a connection, and a phone that made one.
async fn connected(dir: &Path) -> (tokio::task::JoinHandle<Result<bool>>, Phone) {
    let (here, there) = tokio::io::duplex(64 * 1024);
    let desk = Arc::new(desk(dir));
    let taking = tokio::spawn(async move { receive(here, &desk).await });
    let mut frames = Frames::new(there);
    let info = endpoint_info(NAME).unwrap();
    let request = Out::new().bytes(1, b"AB12").bytes(6, &info);
    frames
        .send(&frame(CONNECTION_REQUEST, 2, request))
        .await
        .unwrap();
    let sender = Sender::new();
    frames.send(&sender.init).await.unwrap();
    let answer = frames.must().await.unwrap();
    frames.send(&sender.finish).await.unwrap();
    let (channel, auth) = sender.done(&answer);
    let yes = Out::new().int(1, 0).int(3, 1);
    frames
        .send(&frame(CONNECTION_RESPONSE, 3, yes))
        .await
        .unwrap();
    let said = frames.must().await.unwrap();
    assert_eq!(unframe(&said).unwrap().0, CONNECTION_RESPONSE);
    frames.channel = Some(channel);
    let phone = Phone {
        frames,
        pin: secure::pin(&auth),
    };
    (taking, phone)
}

impl Phone {
    /// The next of the sharing's messages, whole.
    async fn heard(&mut self) -> (i64, Vec<u8>) {
        let mut whole = Vec::new();
        loop {
            let message = self.frames.must().await.unwrap();
            let (kind, said) = unframe(&message).unwrap();
            if kind != PAYLOAD {
                continue;
            }
            let chunk = said.message(4).unwrap().message(3).unwrap();
            whole.extend_from_slice(chunk.bytes(3).unwrap_or_default());
            if chunk.int(1) == Some(1) {
                return (unframe(&whole).unwrap().0, whole);
            }
        }
    }

    async fn meet(&mut self) {
        assert_eq!(self.heard().await.0, PAIRED_KEY);
        let key = Out::new().bytes(1, &[1; 72]).bytes(2, &[2; 6]);
        self.frames.say(PAIRED_KEY, 4, key).await.unwrap();
        assert_eq!(self.heard().await.0, PAIRED_KEY_RESULT);
        let unable = Out::new().int(1, 3);
        self.frames.say(PAIRED_KEY_RESULT, 5, unable).await.unwrap();
    }

    async fn offer(&mut self, files: &[(&str, i64, usize)]) {
        let mut list = Out::new();
        for (name, id, size) in files {
            let file = Out::new()
                .bytes(1, name.as_bytes())
                .int(3, *id)
                .int(4, *size as i64);
            list = list.message(1, file);
        }
        self.frames.say(INTRODUCTION, 2, list).await.unwrap();
    }

    async fn reply(&mut self) -> i64 {
        let (kind, whole) = self.heard().await;
        assert_eq!(kind, RESPONSE);
        let (_, said) = unframe(&whole).unwrap();
        said.message(3).unwrap().int(1).unwrap()
    }

    async fn file(&mut self, id: i64, bytes: &[u8]) {
        for (n, part) in bytes.chunks(1000).enumerate() {
            let piece = piece(id, 2, bytes.len(), n * 1000, part, false);
            self.frames.send(&piece).await.unwrap();
        }
        let end = piece(id, 2, bytes.len(), bytes.len(), &[], true);
        self.frames.send(&end).await.unwrap();
    }
}

/// The offer once it is listed.
async fn listed(dir: &Path) -> Offer {
    for _ in 0..200 {
        if let Some(offer) = quick_share::read_offers(dir, now_unix()).pop() {
            return offer;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("no offer was listed");
}

#[tokio::test]
async fn files_come_once_the_owner_says_yes() {
    let dir = folder("yes");
    let (taking, mut phone) = connected(&dir).await;
    phone.meet().await;
    let photo: Vec<u8> = (0..70_000u32).map(|n| n as u8).collect();
    phone
        .offer(&[
            ("photo த.jpg", 7, photo.len()),
            ("../../up/.bashrc", -8, 3),
            ("empty.txt", 9, 0),
        ])
        .await;
    let offer = listed(&dir).await;
    assert_eq!((offer.from.as_str(), offer.count), (NAME, 3));
    assert_eq!(offer.pin, phone.pin, "both show one number");
    assert_eq!(offer.bytes, 70_003);
    assert!(
        std::fs::read_dir(dir.join("into"))
            .unwrap()
            .next()
            .is_none()
    );
    quick_share::answer(&dir, &offer.id, true, now_unix()).unwrap();
    assert_eq!(phone.reply().await, Reply::Accept as i64);
    phone.file(7, &photo).await;
    phone.file(-8, b"abc").await;
    phone.file(9, b"").await;
    // The sender's beat is answered, by its number.
    let beat = Out::new().int(1, 0).int(2, 41);
    phone
        .frames
        .send(&frame(KEEP_ALIVE, 6, beat))
        .await
        .unwrap();
    loop {
        let message = phone.frames.must().await.unwrap();
        let (kind, said) = unframe(&message).unwrap();
        let said = said.message(6);
        if kind == KEEP_ALIVE && said.and_then(|b| b.int(1)) == Some(1) {
            assert_eq!(said.unwrap().int(2), Some(41));
            break;
        }
    }
    phone
        .frames
        .send(&frame(DISCONNECT, 7, Out::new()))
        .await
        .unwrap();
    assert!(taking.await.unwrap().unwrap());
    assert_eq!(std::fs::read(dir.join("into/photo த.jpg")).unwrap(), photo);
    assert_eq!(std::fs::read(dir.join("into/empty.txt")).unwrap(), b"");
    let kept = std::fs::read_dir(dir.join("into")).unwrap().count();
    assert_eq!(kept, 3, "the climbing name stayed in the folder");
    let left = std::fs::read_dir(dir.join(QUICK_SHARE_PARTS_DIR)).unwrap();
    assert_eq!(left.count(), 0);
    assert!(quick_share::read_offers(&dir, now_unix()).is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_no_and_what_is_no_file_are_told_so() {
    let dir = folder("no");
    let (taking, mut phone) = connected(&dir).await;
    phone.meet().await;
    phone.offer(&[("a.txt", 1, 3)]).await;
    let offer = listed(&dir).await;
    quick_share::answer(&dir, &offer.id, false, now_unix()).unwrap();
    assert_eq!(phone.reply().await, Reply::Reject as i64);
    drop(phone);
    assert!(!taking.await.unwrap().unwrap());

    let (taking, mut phone) = connected(&dir).await;
    phone.meet().await;
    let text = Out::new().message(2, Out::new().int(3, 1).int(4, 5));
    phone.frames.say(INTRODUCTION, 2, text).await.unwrap();
    assert_eq!(phone.reply().await, Reply::Unsupported as i64);
    drop(phone);
    assert!(!taking.await.unwrap().unwrap());
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn files_before_the_yes_or_past_their_size_end_it_with_nothing_kept() {
    let dir = folder("early");
    let (taking, mut phone) = connected(&dir).await;
    phone.meet().await;
    phone.offer(&[("a.txt", 1, 3)]).await;
    listed(&dir).await;
    phone.file(1, b"abc").await;
    assert!(taking.await.unwrap().is_err());
    assert!(
        quick_share::read_offers(&dir, now_unix()).is_empty(),
        "the question goes with it"
    );

    for (id, bytes) in [(1, &b"abcd"[..]), (1, b"ab"), (2, b"abc")] {
        let (taking, mut phone) = connected(&dir).await;
        phone.meet().await;
        phone.offer(&[("a.txt", 1, 3)]).await;
        let offer = listed(&dir).await;
        quick_share::answer(&dir, &offer.id, true, now_unix()).unwrap();
        assert_eq!(phone.reply().await, Reply::Accept as i64);
        phone.file(id, bytes).await;
        assert!(taking.await.unwrap().is_err(), "{id} {bytes:?}");
    }
    let kept = std::fs::read_dir(dir.join("into")).unwrap().count();
    assert_eq!(kept, 0);
    let left = std::fs::read_dir(dir.join(QUICK_SHARE_PARTS_DIR)).unwrap();
    assert_eq!(left.count(), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_pause_takes_the_question_down_and_says_no() {
    let dir = folder("pause");
    let (taking, mut phone) = connected(&dir).await;
    phone.meet().await;
    phone.offer(&[("a.txt", 1, 3)]).await;
    let offer = listed(&dir).await;
    let paused = crate::paused::paused_for_test();
    assert_eq!(phone.reply().await, Reply::Reject as i64);
    assert!(quick_share::read_offers(&dir, now_unix()).is_empty());
    drop(paused);
    // A yes given as it went is nobody's any more.
    quick_share::answer(&dir, &offer.id, true, now_unix()).unwrap();
    drop(phone);
    assert!(!taking.await.unwrap().unwrap());
    assert_eq!(std::fs::read_dir(dir.join("into")).unwrap().count(), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(start_paused = true)]
async fn empty_pieces_do_not_hold_a_connection_open() {
    let dir = folder("empty");
    let (taking, mut phone) = connected(&dir).await;
    phone.meet().await;
    phone.offer(&[("a.txt", 1, 3)]).await;
    let offer = listed(&dir).await;
    quick_share::answer(&dir, &offer.id, true, now_unix()).unwrap();
    assert_eq!(phone.reply().await, Reply::Accept as i64);
    let began = Instant::now();
    while !taking.is_finished() && began.elapsed() < PIECE_WAIT * 4 {
        let nothing = piece(1, 2, 3, 0, &[], false);
        let _ = phone.frames.send(&nothing).await;
        tokio::time::sleep(PIECE_WAIT / 3).await;
    }
    assert!(taking.is_finished(), "still open");
    assert!(taking.await.unwrap().is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_message_too_long_ends_it_at_its_length() {
    let dir = folder("long");
    let (here, mut there) = tokio::io::duplex(1024);
    let desk = Arc::new(desk(&dir));
    there.write_all(&[0, 1, 0, 1]).await.unwrap();
    assert!(receive(here, &desk).await.is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_name_is_shown_safely_and_announced_whole() {
    assert_eq!(shown("Pixel\n\u{202e}8"), "Pixel8");
    assert_eq!(shown(" \u{200b} "), "A device");
    assert_eq!(shown(&"x".repeat(500)).len(), 60);
    let info = endpoint_info("மேசை").unwrap();
    assert_eq!(info[0], 0b0000_0110, "a laptop, shown to all");
    assert_eq!(name_in(&info).unwrap(), "மேசை");
    let long = endpoint_info(&"த".repeat(90)).unwrap();
    assert!(long.len() <= 131);
    assert_eq!(name_in(&long).unwrap(), "த".repeat(33));
    let mut hidden = info.clone();
    hidden[0] |= 0x10;
    assert_eq!(name_in(&hidden), None);
    assert_eq!(name_in(&info[..20]), None, "cut short");
    assert_eq!(name_in(&[]), None);
}

#[test]
fn the_record_is_named_as_senders_expect() {
    let name = instance().unwrap();
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(&name)
        .unwrap();
    assert_eq!((name.len(), bytes.len(), bytes[0]), (14, 10, 0x23));
    assert!(bytes[1..5].iter().all(u8::is_ascii_alphanumeric));
    assert_eq!(bytes[5..], [0xfc, 0x9f, 0x5e, 0, 0]);
}

#[test]
fn an_address_told_no_waits() {
    let ip: IpAddr = "192.0.2.77".parse().unwrap();
    assert!(may_ask(ip));
    refused(ip);
    assert!(!may_ask(ip));
    assert!(may_ask("192.0.2.78".parse().unwrap()));
}
