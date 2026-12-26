use super::*;

const TOKEN: &str = "abcdefghjk";

struct Served {
    link: Arc<Link>,
    at: SocketAddr,
    dir: PathBuf,
    closed: CancellationToken,
}

impl Drop for Served {
    fn drop(&mut self) {
        self.closed.cancel();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A link on loopback giving a file of each of `files`.
async fn served(name: &str, files: &[(&str, &[u8])], receive: bool) -> Served {
    served_for(name, files, receive, Duration::from_secs(300)).await
}

async fn served_for(name: &str, files: &[(&str, &[u8])], receive: bool, lasts: Duration) -> Served {
    let dir = std::env::temp_dir().join(format!("pd-blink-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("in")).unwrap();
    let paths: Vec<PathBuf> = files
        .iter()
        .enumerate()
        .map(|(n, (_, bytes))| {
            // By number: Windows takes no name with a `<` in it.
            let path = dir.join(format!("{n}.file"));
            std::fs::write(&path, bytes).unwrap();
            path
        })
        .collect();
    let mut given = shared(&paths).unwrap();
    for (given, (name, _)) in given.iter_mut().zip(files) {
        given.name = name.to_string();
    }
    let link = Arc::new(Link {
        token: TOKEN.into(),
        files: given,
        receive,
        parts: dir.join("parts"),
        into: dir.join("in"),
        received: Mutex::default(),
        begun: AtomicU32::new(0),
        until: tokio::time::Instant::now() + lasts,
    });
    let mut listeners = listen(&[Ipv4Addr::LOCALHOST], [0]).await;
    let (at, listener) = listeners.remove(0);
    let closed = CancellationToken::new();
    tokio::spawn(serve(
        listener,
        link.clone(),
        Arc::default(),
        closed.clone(),
        CancellationToken::new(),
    ));
    Served {
        link,
        at,
        dir,
        closed,
    }
}

/// Send `request` whole and read the answer to its end: its head and body.
async fn send(at: SocketAddr, request: &[u8]) -> (String, Vec<u8>) {
    let mut stream = TcpStream::connect(at).await.unwrap();
    stream.write_all(request).await.unwrap();
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).await.unwrap();
    let end = answer.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    (
        String::from_utf8(answer[..end].to_vec()).unwrap(),
        answer[end + 4..].to_vec(),
    )
}

async fn get(at: SocketAddr, path: &str, more: &str) -> (String, Vec<u8>) {
    let head = format!("GET {path} HTTP/1.1\r\nHost: x\r\n{more}\r\n");
    send(at, head.as_bytes()).await
}

async fn put(at: SocketAddr, path: &str, body: &[u8]) -> (String, Vec<u8>) {
    let head = format!(
        "PUT {path} HTTP/1.1\r\nHost: x\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    send(at, &[head.as_bytes(), body].concat()).await
}

#[tokio::test]
async fn the_page_lists_the_files_and_gives_each_by_its_number() {
    let served = served(
        "gives",
        &[
            ("a b.txt", b"hello"),
            ("<img src=x>.html", b"<script>1</script>"),
        ],
        false,
    )
    .await;
    let (head, body) = get(served.at, "/abcdefghjk/", "").await;
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(head.contains("default-src 'none'"), "{head}");
    assert!(head.contains("no-store") && head.contains("no-referrer"));
    let body = String::from_utf8(body).unwrap();
    assert!(body.contains("href=\"f/0/a%20b.txt\""), "{body}");
    assert!(body.contains("5 B"));
    assert!(!body.contains("<img"), "a name is text, not markup");
    assert!(!body.contains("{{"), "every word filled in");
    assert!(!body.contains("id=\"pick\""), "it takes nothing");

    let (head, body) = get(served.at, "/abcdefghjk/f/0/a%20b.txt", "").await;
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(head.contains("attachment; filename=\"a b.txt\"; filename*=UTF-8''a%20b.txt"));
    assert_eq!(body, b"hello");
    let (head, _) = get(served.at, "/abcdefghjk/f/1/x", "").await;
    assert!(head.contains("application/octet-stream"), "never a page");
    assert_eq!(served.link.files[0].taken.load(Ordering::Relaxed), 1);

    let (head, body) = get(served.at, "/abcdefghjk/f/0", "Range: bytes=1-2\r\n").await;
    assert!(head.starts_with("HTTP/1.1 206"), "{head}");
    assert!(head.contains("Content-Range: bytes 1-2/5"));
    assert_eq!(body, b"el");
    let (_, body) = get(served.at, "/abcdefghjk/f/0", "Range: bytes=4-4\r\n").await;
    assert_eq!(body, b"o");
    let (head, _) = get(served.at, "/abcdefghjk/f/0", "Range: bytes=9-\r\n").await;
    assert!(head.starts_with("HTTP/1.1 416"), "{head}");
    assert_eq!(
        served.link.files[0].taken.load(Ordering::Relaxed),
        1,
        "a part is not a taking"
    );
    let (head, _) = get(served.at, "/abcdefghjk", "").await;
    assert!(head.contains("Location: /abcdefghjk/"), "{head}");
}

#[tokio::test]
async fn a_wrong_address_or_number_gets_nothing() {
    let served = served("wrong", &[("a.txt", b"hello")], false).await;
    for path in [
        "/",
        "/abcdefghjx/",
        "/abcdefghjk/f/7",
        "/abcdefghjk/f/-1",
        "/abcdefghjk/f/0/../../a.txt",
        "/abcdefghjk/f/%2e%2e/a.txt",
        "/abcdefghjk/etc/passwd",
        "/f/0",
    ] {
        let (head, body) = get(served.at, path, "").await;
        assert!(head.starts_with("HTTP/1.1 404"), "{path}: {head}");
        assert_eq!(body, b"Not found", "{path}");
    }
    let (head, _) = put(served.at, "/abcdefghjk/up/x.txt", b"no").await;
    assert!(head.starts_with("HTTP/1.1 403"), "not asked for: {head}");
    // A file since deleted.
    std::fs::remove_file(served.dir.join("0.file")).unwrap();
    let (head, _) = get(served.at, "/abcdefghjk/f/0", "").await;
    assert!(head.starts_with("HTTP/1.1 404"), "{head}");
}

#[tokio::test]
async fn a_file_that_comes_is_kept_under_a_safe_name_and_never_over_another() {
    let served = served("takes", &[], true).await;
    let (_, page) = get(served.at, "/abcdefghjk/", "").await;
    assert!(String::from_utf8(page).unwrap().contains("id=\"pick\""));
    let big = vec![7u8; 700_000];
    let (head, _) = put(served.at, "/abcdefghjk/up/photo.jpg", &big).await;
    assert!(head.starts_with("HTTP/1.1 201"), "{head}");
    let (head, _) = put(served.at, "/abcdefghjk/up/photo.jpg", b"second").await;
    assert!(head.starts_with("HTTP/1.1 201"), "{head}");
    let (head, _) = put(served.at, "/abcdefghjk/up/.bashrc", b"x").await;
    assert!(head.starts_with("HTTP/1.1 201"), "{head}");
    let into = served.dir.join("in");
    assert_eq!(std::fs::read(into.join("photo.jpg")).unwrap(), big);
    assert_eq!(
        std::fs::read(into.join("photo (1).jpg")).unwrap(),
        b"second"
    );
    assert!(into.join("bashrc").exists(), "never hidden");
    assert_eq!(
        *served.link.received.lock().unwrap(),
        ["photo.jpg", "photo (1).jpg", "bashrc"]
    );
    let left = std::fs::read_dir(served.dir.join("parts")).unwrap().count();
    assert_eq!(left, 0, "nothing half-made is left");
}

#[tokio::test]
async fn a_link_past_its_end_answers_nothing_more() {
    let served = served_for("over", &[("a.txt", b"hello")], true, Duration::ZERO).await;
    for path in ["/abcdefghjk/", "/abcdefghjk/f/0"] {
        let (head, _) = get(served.at, path, "").await;
        assert!(head.starts_with("HTTP/1.1 410"), "{path}: {head}");
    }
    let (head, _) = put(served.at, "/abcdefghjk/up/x.txt", b"late").await;
    assert!(head.starts_with("HTTP/1.1 410"), "{head}");
    assert_eq!(std::fs::read_dir(served.dir.join("in")).unwrap().count(), 0);
}

#[tokio::test]
async fn a_file_cut_off_or_too_large_leaves_nothing() {
    let served = served("cut", &[], true).await;
    let mut stream = TcpStream::connect(served.at).await.unwrap();
    stream
        .write_all(b"PUT /abcdefghjk/up/x.bin HTTP/1.1\r\nContent-Length: 100\r\n\r\nshort")
        .await
        .unwrap();
    stream.shutdown().await.unwrap();
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).await.unwrap();
    assert!(answer.is_empty());
    let huge = format!(
        "PUT /abcdefghjk/up/x.bin HTTP/1.1\r\nContent-Length: {}\r\n\r\n",
        MAX_UPLOAD + 1
    );
    assert!(send(served.at, huge.as_bytes()).await.0.contains(" 413 "));
    let no_size = b"PUT /abcdefghjk/up/x.bin HTTP/1.1\r\n\r\n";
    assert!(send(served.at, no_size).await.0.contains(" 411 "));
    served
        .link
        .begun
        .store(MAX_UPLOADS as u32, Ordering::Relaxed);
    let (head, _) = put(served.at, "/abcdefghjk/up/x.bin", b"x").await;
    assert!(head.contains(" 403 "), "{head}");
    assert_eq!(std::fs::read_dir(served.dir.join("in")).unwrap().count(), 0);
    let parts = std::fs::read_dir(served.dir.join("parts")).unwrap().count();
    assert_eq!(parts, 0);
}

#[test]
fn only_a_home_network_reaches_it() {
    for ip in ["192.168.1.9", "10.0.0.2", "172.16.5.5", "127.0.0.1"] {
        assert!(at_home(ip.parse().unwrap()), "{ip}");
    }
    for ip in ["8.8.8.8", "100.100.1.1", "172.32.0.1", "2001:db8::1"] {
        assert!(!at_home(ip.parse().unwrap()), "{ip}");
    }
    assert!(at_home("::ffff:192.168.1.9".parse().unwrap()));
}

#[test]
fn an_address_takes_so_many_connections_and_gives_them_back() {
    let crowd = Arc::new(Crowd::default());
    let one: IpAddr = "192.168.1.9".parse().unwrap();
    let held: Vec<_> = (0..MAX_FROM_ONE).map(|_| crowd.enter(one)).collect();
    assert!(held.iter().all(Option::is_some));
    assert!(crowd.enter(one).is_none());
    assert!(crowd.enter("192.168.1.8".parse().unwrap()).is_some());
    drop(held);
    assert!(crowd.enter(one).is_some());
}

#[test]
fn a_folder_or_a_missing_file_makes_no_link_and_the_token_is_new() {
    let dir = std::env::temp_dir();
    assert!(
        shared(std::slice::from_ref(&dir))
            .unwrap_err()
            .contains("folder")
    );
    assert!(
        shared(&[dir.join("pd-not-there")])
            .unwrap_err()
            .contains("not found")
    );
    assert_eq!(new_token().len(), TOKEN.len());
    assert_ne!(new_token(), new_token());
    assert!(same(TOKEN, TOKEN) && !same(TOKEN, "abcdefghjx") && !same(TOKEN, "abc"));
}
