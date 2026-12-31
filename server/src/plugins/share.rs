use pocketdesk_core::error::{PocketdeskError, Result};
use pocketdesk_core::protocol::kdeconnect::{
    DeviceSender, NetworkPacket, OpenLinkStream, Plugin, TransferIo,
};
use pocketdesk_core::protocol::partials::{Record, Store};
use pocketdesk_core::protocol::transfer::{self, Have, Pace, TransferError};
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::AsyncWriteExt;

/// The largest file a phone may send: a bound on disk use, not a policy.
const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024 * 1024;
/// How long to wait for the phone to take the data connection.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Longest file name kept, in bytes (Linux allows 255).
const MAX_NAME_BYTES: usize = 200;
/// Transfers running at once; more are refused, not queued.
const MAX_TRANSFERS: usize = 4;
/// Unfinished files kept per phone, and in all (T6a). The age limit is the
/// `transfer_keep_hours` setting.
const PARTIALS_PER_PHONE: usize = 4;
const PARTIALS_TOTAL_BYTES: u64 = 16 * 1024 * 1024 * 1024;

/// Hours an unfinished file is kept (`transfer_keep_hours`); 0 keeps none.
static KEEP_HOURS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(24);

/// Set how long unfinished files are kept, from the config at start.
pub fn configure(keep_hours: u32) {
    KEEP_HOURS.store(keep_hours, std::sync::atomic::Ordering::Relaxed);
}

fn partial_limits() -> pocketdesk_core::protocol::partials::Limits {
    let hours = KEEP_HOURS.load(std::sync::atomic::Ordering::Relaxed);
    pocketdesk_core::protocol::partials::Limits {
        max_age_secs: u64::from(hours) * 3600,
        per_device: PARTIALS_PER_PHONE,
        total_bytes: PARTIALS_TOTAL_BYTES,
    }
}

/// Where unfinished files from phones wait for a retry: in the state
/// folder (owner-only), never in Downloads, so no half file sits where the
/// person looks.
pub(crate) fn partials() -> Option<Store> {
    crate::state::state_dir()
        .ok()
        .map(|dir| Store::new(dir.join("partials")))
}

/// The partial files a receive is writing now, by file name. The sweep
/// leaves these alone: a transfer without a record yet (its first commit
/// not reached, or nothing kept) is still using its file.
fn active_parts() -> &'static std::sync::Mutex<std::collections::HashSet<String>> {
    static ACTIVE: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> =
        std::sync::OnceLock::new();
    ACTIVE.get_or_init(Default::default)
}

/// Marks a partial file in use for as long as it lives.
struct InUse(String);

impl InUse {
    fn new(location: &str) -> Self {
        active_parts()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(location.to_string());
        InUse(location.to_string())
    }
}

impl Drop for InUse {
    fn drop(&mut self) {
        active_parts()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.0);
    }
}

fn in_use(location: &str) -> bool {
    active_parts()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains(location)
}

/// A finished file on its way from its partial into its folder (a copy, when
/// they are on two volumes), and where it is once there.
#[derive(Clone)]
struct BeingPlaced {
    dir: PathBuf,
    name: String,
    placed: tokio::sync::watch::Receiver<Option<PathBuf>>,
}

/// The files being placed, by their partial's path.
fn being_placed() -> &'static std::sync::Mutex<std::collections::HashMap<PathBuf, BeingPlaced>> {
    static PLACING: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<PathBuf, BeingPlaced>>,
    > = std::sync::OnceLock::new();
    PLACING.get_or_init(Default::default)
}

/// How long a file is remembered after a placing that outlasted its
/// sender's wait: the phone's longest pause before a retry is 45 s.
const PLACED_LATE_KEPT: Duration = Duration::from_secs(90);

/// Marks a file as being placed for as long as it lives, so a sender whose
/// wait ran out meanwhile is told how it went, not sent the file again.
struct Placing {
    part: PathBuf,
    placed: tokio::sync::watch::Sender<Option<PathBuf>>,
}

impl Placing {
    fn begin(part: &Path, dir: &Path, name: &str) -> Self {
        let (placed, receiver) = tokio::sync::watch::channel(None);
        let entry = BeingPlaced {
            dir: dir.to_path_buf(),
            name: name.to_string(),
            placed: receiver,
        };
        being_placed()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(part.to_path_buf(), entry);
        Self {
            part: part.to_path_buf(),
            placed,
        }
    }

    /// The placing of `part`, to `name` in `dir`, that is under way.
    fn of(part: &Path, dir: &Path, name: &str) -> Option<BeingPlaced> {
        being_placed()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(part)
            // The same file sent somewhere else too is a send of its own.
            .filter(|p| p.dir == dir && p.name == name)
            // Moved or deleted since: sent again as any other.
            .filter(|p| p.placed.borrow().as_ref().is_none_or(|at| at.is_file()))
            .cloned()
    }

    /// Forget the placing of `part`, if it is still `placed`'s.
    fn forget(part: &Path, placed: &tokio::sync::watch::Receiver<Option<PathBuf>>) {
        let mut all = being_placed().lock().unwrap_or_else(|e| e.into_inner());
        if all.get(part).is_some_and(|p| p.placed.same_channel(placed)) {
            all.remove(part);
        }
    }
}

impl Drop for Placing {
    fn drop(&mut self) {
        Self::forget(&self.part, &self.placed.subscribe());
    }
}

/// Whether the sender of the file at `path` may still ask if it arrived
/// whole ([`confirm_placed`]).
pub(crate) fn may_be_asked_for(path: &Path) -> bool {
    being_placed()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .values()
        .any(|p| p.placed.borrow().as_deref() == Some(path))
}

/// Answer a retry of a file an earlier attempt received whole and is still
/// placing: the sender hears "saved" once it is there, and sends nothing
/// again. The earlier attempt announces it.
async fn confirm_placed(
    route: Route,
    key: &str,
    size: u64,
    part: &Path,
    mut placing: BeingPlaced,
) -> Result<PathBuf> {
    let mut stream = route.open().await?;
    if route.presents_key() {
        present_key(&mut stream, key).await?;
    }
    tracing::info!(
        "A retry of {} waits for it to be put in place",
        placing.name
    );
    let mut placed = None;
    let held = async {
        let path = placing
            .placed
            .wait_for(Option::is_some)
            .await
            .ok()
            .and_then(|path| path.clone())
            .ok_or_else(|| std::io::Error::other("it could not be put in place"))?;
        let file = tokio::fs::File::open(&path).await?;
        placed = Some(path);
        Ok(file)
    };
    let confirmed = transfer::confirm(&mut stream, size, held, Pace::DEFAULT).await;
    if let Err(e) = confirmed {
        // Changed here since (the person edited it): it is theirs now, and
        // the next attempt is received as any other, beside it.
        if placed.is_some() && !matches!(e, TransferError::Io(_)) {
            Placing::forget(part, &placing.placed);
        }
        return Err(io_error("receive", e));
    }
    transfer::finish(&mut stream, true, Pace::DEFAULT).await;
    placed.ok_or_else(|| io_error("receive", "not placed"))
}

/// Drop unfinished files past `limits`, with their bytes, and any bytes
/// whose record is gone; never one a receive is using now.
pub(crate) fn sweep_partials(store: &Store, limits: pocketdesk_core::protocol::partials::Limits) {
    let now = pocketdesk_core::local::pin::now_unix();
    for record in store.sweep(now, limits, |r| in_use(&r.location)) {
        let _ = std::fs::remove_file(store.dir().join(&record.location));
    }
    let kept: std::collections::HashSet<String> =
        store.all().into_iter().map(|r| r.location).collect();
    if let Ok(entries) = std::fs::read_dir(store.dir()) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.ends_with(".part") && !kept.contains(&name) && !in_use(&name) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

/// Sweep the unfinished files now and every hour.
pub fn spawn_partials_sweep() {
    tokio::spawn(async {
        loop {
            if let Some(store) = partials() {
                let _ =
                    tokio::task::spawn_blocking(move || sweep_partials(&store, partial_limits()))
                        .await;
            }
            tokio::time::sleep(Duration::from_secs(3600)).await;
        }
    });
}

/// The phone asks for a file (F7b): `{path | offer, port, key}`. It listens
/// on `port`, and the desktop dials it, as for a share, so the bytes go to
/// the transport's peer and nowhere the phone names.
pub const FETCH: &str = "kdeconnect.pocketdesk.file_fetch";
/// A download the desktop will not make, and why: `{key, reason}`, so the
/// phone stops waiting at once instead of at its listener's timeout.
pub const FETCH_REFUSED: &str = "kdeconnect.pocketdesk.file_fetch_refused";
/// The phone asks for a whole folder from the remote browser: `{path}`.
/// It is offered as the owner's folder sends are (`offers`), and always
/// answered (`offers::FOLDER_FETCH_REPLY`).
pub const FOLDER_FETCH: &str = "kdeconnect.pocketdesk.folder_fetch";

/// Transfers running at once from one phone, so one phone cannot hold every
/// slot and starve the others (R3). Two, not one: a phone sends its next
/// queued file as soon as it reads the last one's status byte, which can be
/// before the desktop has given that slot back, and an image sync or a
/// download should not wait on a long share.
const MAX_TRANSFERS_PER_PHONE: usize = 2;

/// The transfer slots: so many for the desktop, and fewer for one phone.
pub(crate) struct TransferSlots {
    total: std::sync::Arc<tokio::sync::Semaphore>,
    per_phone: usize,
    running: std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String, usize>>>,
}

/// One running transfer's place, given back (to the desktop and its phone)
/// when it is dropped.
pub(crate) struct TransferSlot {
    _permit: tokio::sync::OwnedSemaphorePermit,
    phone: String,
    running: std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String, usize>>>,
}

impl TransferSlots {
    fn new(total: usize, per_phone: usize) -> Self {
        Self {
            total: std::sync::Arc::new(tokio::sync::Semaphore::new(total)),
            per_phone,
            running: Default::default(),
        }
    }

    /// A slot for a transfer with `phone`, or why there is none.
    pub(crate) fn take(&self, phone: &str) -> std::result::Result<TransferSlot, String> {
        let mut running = self.running.lock().unwrap_or_else(|e| e.into_inner());
        if running.get(phone).copied().unwrap_or(0) >= self.per_phone {
            return Err("this phone's last transfer is still running".to_string());
        }
        let permit = self
            .total
            .clone()
            .try_acquire_owned()
            .map_err(|_| "the desktop is busy with other transfers".to_string())?;
        *running.entry(phone.to_string()).or_insert(0) += 1;
        Ok(TransferSlot {
            _permit: permit,
            phone: phone.to_string(),
            running: self.running.clone(),
        })
    }
}

impl Drop for TransferSlot {
    fn drop(&mut self) {
        let mut running = self.running.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(n) = running.get_mut(&self.phone) {
            *n -= 1;
            if *n == 0 {
                running.remove(&self.phone);
            }
        }
    }
}

/// The transfer slots, shared by every connection.
pub(crate) fn transfer_slots() -> &'static TransferSlots {
    static SLOTS: std::sync::OnceLock<TransferSlots> = std::sync::OnceLock::new();
    SLOTS.get_or_init(|| TransferSlots::new(MAX_TRANSFERS, MAX_TRANSFERS_PER_PHONE))
}

/// A share request's folder fields (T6b): the send's id, the top folder's
/// name and the file's path under it, as a list of names. `None` for a
/// plain file.
fn folder_of(body: &serde_json::Value) -> Option<(String, String, Vec<String>)> {
    let folder_id = body.get("folderId")?.as_str()?.to_string();
    let folder = body.get("folder")?.as_str()?.to_string();
    let path = body
        .get("path")?
        .as_array()?
        .iter()
        .map(|p| p.as_str().map(str::to_string))
        .collect::<Option<Vec<_>>>()
        // A path that is not all names is refused by the checks, not
        // quietly treated as a plain file.
        .unwrap_or_default();
    Some((folder_id, folder, path))
}

/// How long the top folder of one folder send is remembered after its last
/// file: its files arrive one after another, and a retry may come minutes
/// later.
const FOLDER_SEND_TTL: Duration = Duration::from_secs(60 * 60);

/// The top folder each folder send (T6b) put its files under, by the phone
/// and the send's id, so every file of one send lands in one new folder
/// and two sends never mix.
#[derive(Default)]
pub(crate) struct FolderTops {
    tops: std::sync::Mutex<
        std::collections::HashMap<(String, String), (PathBuf, std::time::Instant)>,
    >,
}

impl FolderTops {
    /// Where a file of `device`'s folder send `folder_id` goes: the folder
    /// for its `path` (components under the top, the file's name last),
    /// made if needed, and the file's name. The top is a new folder in
    /// `downloads` named like `folder` (`Name`, `Name (1)`…), made by the
    /// send's first file. A path that could leave the top is refused.
    pub(crate) fn place(
        &self,
        downloads: &Path,
        device: &str,
        folder_id: &str,
        folder: &str,
        path: &[String],
    ) -> std::result::Result<(PathBuf, String), String> {
        self.place_at(
            downloads,
            device,
            folder_id,
            folder,
            path,
            std::time::Instant::now(),
        )
    }

    fn place_at(
        &self,
        downloads: &Path,
        device: &str,
        folder_id: &str,
        folder: &str,
        path: &[String],
        now: std::time::Instant,
    ) -> std::result::Result<(PathBuf, String), String> {
        if !is_transfer_key(folder_id) {
            return Err("no usable folder id".to_string());
        }
        if let Some(problem) = pocketdesk_core::protocol::relpath::component_problem(folder) {
            return Err(format!("the folder's name: {problem}"));
        }
        if let Some(problem) = pocketdesk_core::protocol::relpath::path_problem(path) {
            return Err(format!("the file's place in the folder: {problem}"));
        }
        let (name, within) = path.split_last().ok_or("no file name")?;
        let top = {
            let mut tops = self.tops.lock().unwrap_or_else(|e| e.into_inner());
            tops.retain(|_, (_, at)| now.saturating_duration_since(*at) < FOLDER_SEND_TTL);
            let key = (device.to_string(), folder_id.to_string());
            match tops.get_mut(&key) {
                // Each file keeps its send remembered a while longer.
                Some((top, at)) => {
                    *at = now;
                    top.clone()
                }
                None => {
                    let top = new_folder(downloads, folder)?;
                    tops.insert(key, (top.clone(), now));
                    top
                }
            }
        };
        let dir = within.iter().fold(top.clone(), |dir, part| dir.join(part));
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("could not make {}: {e}", dir.display()))?;
        // Each component was checked, but the folder on disk has the last
        // word (a link planted inside the top would show here).
        let real_top = std::fs::canonicalize(&top).map_err(|e| e.to_string())?;
        let real_dir = std::fs::canonicalize(&dir).map_err(|e| e.to_string())?;
        if !real_dir.starts_with(&real_top) {
            return Err("the file's folder leads out of the sent folder".to_string());
        }
        Ok((dir, name.clone()))
    }
}

impl FolderTops {
    /// Bytes of a file of `device`'s folder send `folder_id` arrived: the
    /// send is remembered from now, not from the file's start, so one that
    /// takes longer than [`FOLDER_SEND_TTL`] does not split the folder.
    fn touch_at(&self, device: &str, folder_id: &str, now: std::time::Instant) {
        let mut tops = self.tops.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, at)) = tops.get_mut(&(device.to_string(), folder_id.to_string())) {
            *at = now;
        }
    }

    /// The top folder `device`'s folder send `folder_id` is saving into.
    pub(crate) fn top(&self, device: &str, folder_id: &str) -> Option<PathBuf> {
        let tops = self.tops.lock().unwrap_or_else(|e| e.into_inner());
        tops.get(&(device.to_string(), folder_id.to_string()))
            .map(|(top, _)| top.clone())
    }
}

/// `progress`, also keeping `device`'s folder send `folder_id` (none for a
/// plain file) remembered while the file's bytes arrive, once a minute.
fn keeping_folder(
    device: &str,
    folder_id: Option<String>,
    mut progress: impl FnMut(u64) + Send + 'static,
) -> Box<dyn FnMut(u64) + Send> {
    let Some(folder_id) = folder_id else {
        return Box::new(progress);
    };
    let device = device.to_string();
    let mut touched = std::time::Instant::now();
    Box::new(move |bytes| {
        progress(bytes);
        if touched.elapsed() >= Duration::from_secs(60) {
            touched = std::time::Instant::now();
            folder_tops().touch_at(&device, &folder_id, touched);
        }
    })
}

/// A folder in `parent` named like `name` that did not exist before:
/// `name`, else `name (1)`, `name (2)`… Made exclusively, so a send never
/// merges into a folder that is already there.
fn new_folder(parent: &Path, name: &str) -> std::result::Result<PathBuf, String> {
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    for n in 0..1000 {
        let candidate = if n == 0 {
            parent.join(name)
        } else {
            parent.join(format!("{name} ({n})"))
        };
        match std::fs::create_dir(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("could not make {}: {e}", candidate.display())),
        }
    }
    Err(format!("too many folders named like {name}"))
}

/// The folder sends in progress, shared by every connection.
pub(crate) fn folder_tops() -> &'static FolderTops {
    static TOPS: std::sync::OnceLock<FolderTops> = std::sync::OnceLock::new();
    TOPS.get_or_init(FolderTops::default)
}

/// The transfer running for each file, by a key naming it (T6a). A phone
/// whose Wi-Fi dropped retries before this side notices the old connection
/// is dead (no reset arrives, so it waits out its idle limit); its retry
/// replaces the old attempt, which would otherwise hold a transfer slot and
/// work on the same partial file.
#[derive(Default)]
pub(crate) struct Running {
    tasks: tokio::sync::Mutex<std::collections::HashMap<String, tokio::task::JoinHandle<()>>>,
}

impl Running {
    /// End the attempt running under `key`, if any, and wait until it is
    /// gone (its slot and files released).
    pub(crate) async fn supersede(&self, key: &str) {
        let old = self.tasks.lock().await.remove(key);
        if let Some(old) = old {
            tracing::info!("A retry replaces the transfer still running for {key}");
            old.abort();
            let _ = old.await;
        }
    }

    /// Run `work` under `key`; it forgets itself when done.
    pub(crate) async fn spawn(
        &'static self,
        key: String,
        work: impl std::future::Future<Output = ()> + Send + 'static,
    ) {
        let mut tasks = self.tasks.lock().await;
        let handle = tokio::spawn({
            let key = key.clone();
            async move {
                work.await;
                let mut tasks = self.tasks.lock().await;
                if tasks
                    .get(&key)
                    .is_some_and(|t| Some(t.id()) == tokio::task::try_id())
                {
                    tasks.remove(&key);
                }
            }
        });
        // Two requests for one file that both passed `supersede` (a
        // reconnect racing a retry): the newer one wins, and the older is
        // stopped, not left running unseen.
        if let Some(older) = tasks.insert(key, handle) {
            older.abort();
        }
    }

    #[cfg(test)]
    async fn is_running(&self, key: &str) -> bool {
        self.tasks.lock().await.contains_key(key)
    }
}

/// The running transfers, shared by every connection.
pub(crate) fn running() -> &'static Running {
    static RUNNING: std::sync::OnceLock<Running> = std::sync::OnceLock::new();
    RUNNING.get_or_init(Running::default)
}

#[derive(Debug)]
pub struct SharePlugin {
    /// A fixed folder for received files (tests); otherwise each file goes
    /// where [`download_dir`] says at that moment.
    fixed_dir: Option<PathBuf>,
}

impl Default for SharePlugin {
    fn default() -> Self {
        Self::new()
    }
}

/// Where received files go: Downloads, else home; or
/// `POCKETDESK_DOWNLOAD_DIR` (an absolute path), for tests that run two
/// servers on one machine (2h), which would share its real Downloads. The
/// server warns at start when it is set.
pub(crate) fn download_dir() -> Option<PathBuf> {
    if let Some(seam) = std::env::var_os("POCKETDESK_DOWNLOAD_DIR")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
    {
        return Some(seam);
    }
    // The owner's folder (C2), read at each file so a change applies at once;
    // a config that cannot be read now keeps the last one read (C2 review).
    static LAST: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
    let chosen = match pocketdesk_core::local::config::Config::load() {
        Ok(config) => {
            *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(config.downloads_folder.clone());
            config.downloads_folder
        }
        Err(e) => {
            warn_once(&format!(
                "The settings could not be read ({e}); received files go where they went last"
            ));
            LAST.lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
                .unwrap_or_default()
        }
    };
    chosen_folder(&chosen, &protected_dirs())
        .or_else(dirs::download_dir)
        .or_else(dirs::home_dir)
}

/// The owner's folder for received files when it can take them: set,
/// absolute and a folder. Anything else is Downloads, and the log says why.
fn chosen_folder(chosen: &str, protected: &[PathBuf]) -> Option<PathBuf> {
    let chosen = chosen.trim();
    if chosen.is_empty() {
        return None;
    }
    let path = PathBuf::from(chosen);
    if path.is_absolute() && path.is_dir() {
        // Never the server's own folders, nor inside them (C2 review): a
        // paired phone could plant a PIN file or a cast token there.
        let real = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        let theirs = protected.iter().any(|dir| {
            let dir = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.clone());
            real.starts_with(&dir)
        });
        if theirs {
            warn_once(&format!(
                "Received files go to Downloads: the folder chosen for them ({chosen}) is Pocketdesk's own"
            ));
            return None;
        }
        Some(path)
    } else {
        warn_once(&format!(
            "Received files go to Downloads: the folder chosen for them ({chosen}) is not there"
        ));
        None
    }
}

/// `chosen` as a folder that can take kept folders (the kept-folders root):
/// the same rules as for received files.
pub(crate) fn chosen_folder_for(chosen: &str) -> Option<PathBuf> {
    chosen_folder(chosen, &protected_dirs())
}

/// The server's own folders, which received files never go into.
fn protected_dirs() -> Vec<PathBuf> {
    [
        pocketdesk_core::local::paths::state_dir(),
        pocketdesk_core::local::paths::config_dir(),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// Log `message` unless it was the last one logged: a folder of a thousand
/// files says why once.
fn warn_once(message: &str) {
    static LAST: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if *last != message {
        tracing::warn!("{message}");
        *last = message.to_string();
    }
}

impl SharePlugin {
    pub fn new() -> Self {
        Self { fixed_dir: None }
    }

    #[allow(dead_code)]
    pub fn with_download_dir(dir: PathBuf) -> Self {
        Self {
            fixed_dir: Some(dir),
        }
    }
}

#[async_trait::async_trait]
impl Plugin for SharePlugin {
    fn name(&self) -> &'static str {
        "share"
    }

    fn incoming_capabilities(&self) -> &'static [&'static str] {
        &[
            "kdeconnect.share.request",
            FETCH,
            FOLDER_FETCH,
            crate::offers::DECLINE,
            pocketdesk_core::protocol::kept::KEEP_RUN,
            pocketdesk_core::protocol::kept::KEEP_FETCH,
        ]
    }

    fn outgoing_capabilities(&self) -> &'static [&'static str] {
        &[
            "kdeconnect.share.request",
            FETCH_REFUSED,
            crate::offers::OFFER,
            crate::offers::FOLDER_FETCH_REPLY,
        ]
    }

    async fn handle_packet(&self, packet: &NetworkPacket, sender: &dyn DeviceSender) -> Result<()> {
        if packet.packet_type == FETCH {
            handle_fetch(packet, sender).await;
            return Ok(());
        }
        if packet.packet_type == pocketdesk_core::protocol::kept::KEEP_FETCH {
            handle_keep_fetch(packet, sender).await;
            return Ok(());
        }
        if packet.packet_type == FOLDER_FETCH {
            handle_folder_fetch(packet, sender).await;
            return Ok(());
        }
        if packet.packet_type == pocketdesk_core::protocol::kept::KEEP_RUN {
            // A run's deletions and end (a phone's kept folder): disk work,
            // off the reactor.
            let device = sender.device_id().to_string();
            let body = packet.body.clone();
            let config = crate::events::current_config();
            let done = tokio::task::spawn_blocking(move || {
                crate::kept_folders::run(&device, &body, &config)
            })
            .await;
            match done {
                Ok(Err(why)) => tracing::warn!("A kept-folder run was not taken: {why}"),
                Err(e) => tracing::warn!("A kept-folder run failed: {e}"),
                Ok(Ok(())) => {}
            }
            return Ok(());
        }
        if packet.packet_type == crate::offers::DECLINE {
            if let Some(id) = packet.body.get("id").and_then(|v| v.as_str()) {
                let reason = packet
                    .body
                    .get("reason")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                crate::offers::decline(id, &phone_of(sender), reason);
            }
            return Ok(());
        }
        if packet.packet_type.as_str() == "kdeconnect.share.request" {
            let body = &packet.body;

            // Check if there's port info for a file transfer
            if let Some(transfer_info) = body.get("payloadTransferInfo") {
                let name =
                    safe_file_name(body.get("filename").and_then(|v| v.as_str()).unwrap_or(""));
                let modified = received_date(body);
                // The phone hands the bytes only to whoever presents the key
                // it put in this request, so they reach this desktop and no
                // one else on the network. Without one there is nothing to
                // name in a refusal either.
                let Some(key) = transfer_info
                    .get("key")
                    .and_then(|v| v.as_str())
                    .filter(|k| is_transfer_key(k))
                    .map(str::to_string)
                else {
                    tracing::warn!("File share of {name} refused: no transfer key");
                    return Ok(());
                };
                // A file the drive asked for (D8) names its fetch.
                let drive = body
                    .get("drive")
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                // Every refusal is answered, so the phone stops waiting for a
                // connection that will not come, and can say why; a drive
                // fetch's request is told at once too (D8 review).
                let refused = |reason: String| {
                    let name = name.clone();
                    let key = key.clone();
                    let drive = drive.clone();
                    async move {
                        if let Some(id) = &drive {
                            crate::drive::live::failed(id);
                        }
                        tracing::warn!("File share of {name} refused: {reason}");
                        refuse(sender, &key, &reason).await;
                        Ok(())
                    }
                };
                // A port to connect to at home; none asks for a stream on
                // the phone's own link, by the internet road (2c).
                let port = transfer_info
                    .get("port")
                    .and_then(|v| v.as_u64())
                    .and_then(|p| u16::try_from(p).ok())
                    .filter(|p| *p != 0);
                let reach = match reach(sender, port) {
                    Ok(reach) => reach,
                    Err(reason) => return refused(reason).await,
                };
                let size = packet.payload_size.unwrap_or(0);
                if size == 0 || size > MAX_FILE_BYTES {
                    return refused(format!(
                        "a declared size of {size} bytes (empty, or too large)"
                    ))
                    .await;
                }
                if let Err(reason) = fits_the_road(sender, size) {
                    return refused(reason).await;
                }
                let Some(dir) = self.fixed_dir.clone().or_else(download_dir) else {
                    return refused("no downloads or home folder".into()).await;
                };
                // A file the drive asked for (D8) goes to its cache, for the
                // request waiting for it; one no request waits for, refused.
                let dir = match &drive {
                    None => dir,
                    Some(id) => match crate::drive::live::waiting_dir(sender.device_id(), id) {
                        Some(cache) => cache,
                        None => {
                            return refused("not a file this computer's drive asked for".into())
                                .await;
                        }
                    },
                };
                // At home the bytes travel inside TLS with the phone that
                // asked (phase C); on the link, iroh proved both keys.
                let route = match route(reach, sender) {
                    Ok(route) => route,
                    Err(reason) => return refused(reason).await,
                };
                let Some(store) = partials() else {
                    return refused("no state folder for the transfer".into()).await;
                };
                // The phone's id for the file, the same on every attempt: a
                // retry continues what an earlier attempt left (T6a).
                let source = body
                    .get("sourceId")
                    .and_then(|v| v.as_str())
                    .filter(|s| pocketdesk_core::protocol::partials::valid_source(s))
                    .map(str::to_string);
                let from = sender.device_id().to_string();
                // A retry of this file replaces an attempt still running for
                // it, before the slot is taken.
                let running_key = source
                    .as_ref()
                    .map(|s| format!("share:{from}:{s}"))
                    .unwrap_or_else(|| format!("share:{}", uuid::Uuid::new_v4().simple()));
                // The owner cancelled this file while it ran (C1): its retry
                // is told so, and stops.
                if crate::transfers::take_cancelled(&running_key) {
                    return refused(crate::transfers::CANCELLED_HERE.to_string()).await;
                }
                running().supersede(&running_key).await;
                let slot = match transfer_slots().take(sender.device_id()) {
                    Ok(slot) => slot,
                    Err(reason) => return refused(reason.to_string()).await,
                };
                // A file of a folder send (T6b) goes to its place under the
                // send's own new folder; its path was checked part by part.
                // Made only now, so a share refused above leaves no folder.
                // A file of a folder a phone keeps here (never one the drive
                // asked for) goes where the kept folder says, replacing its
                // older copy; every check is made before anything is made.
                let kept = match pocketdesk_core::protocol::kept::kept_file(body) {
                    None => None,
                    Some(_) if drive.is_some() => {
                        return refused("a kept folder is not a drive fetch".into()).await;
                    }
                    Some(Err(reason)) => return refused(reason).await,
                    Some(Ok(file)) => {
                        let device = sender.device_id().to_string();
                        let config = crate::events::current_config();
                        // It may read the file there, and waits for others.
                        match on_disk(move || {
                            crate::kept_folders::accept(&device, &file, size, &config)
                        })
                        .await
                        {
                            Ok(accepted) => Some(accepted),
                            Err(reason) => return refused(reason).await,
                        }
                    }
                };
                let folder_name = match &kept {
                    Some(k) => Some(k.label.clone()),
                    None => folder_of(body).map(|(_, folder, _)| folder),
                };
                let folder = folder_of(body).filter(|_| drive.is_none() && kept.is_none());
                let folder_id = folder.as_ref().map(|(id, _, _)| id.clone());
                let (dir, name, top) = match (&kept, folder) {
                    (Some(k), _) => (k.dir.clone(), k.name.clone(), None),
                    (None, None) => (dir, name.clone(), None),
                    (None, Some((folder_id, folder, path))) => {
                        match folder_tops().place(
                            &dir,
                            sender.device_id(),
                            &folder_id,
                            &folder,
                            &path,
                        ) {
                            Ok((dir, name)) => {
                                let top = folder_tops().top(sender.device_id(), &folder_id);
                                (dir, name, top)
                            }
                            Err(reason) => return refused(reason).await,
                        }
                    }
                };
                let tracker = crate::transfers::track(crate::transfers::Shown {
                    key: running_key.clone(),
                    direction: pocketdesk_core::local::transfers::Direction::FromPhone,
                    device_id: from.clone(),
                    name: name.clone(),
                    folder: folder_name,
                    size,
                });
                running()
                    .spawn(running_key, async move {
                        let progress = keeping_folder(&from, folder_id, tracker.progress());
                        let _tracker = tracker;
                        match receive_file(
                            route,
                            &key,
                            Incoming {
                                dir: &dir,
                                name: &name,
                                size,
                                device: &from,
                                source: source.as_deref(),
                                store: &store,
                                limits: partial_limits(),
                                progress,
                                on_saved: {
                                    let from = from.clone();
                                    let kept = kept.clone();
                                    Box::new(move |path: &Path| match (&drive, &kept) {
                                        // Not received as a share is: no
                                        // notification, list or event.
                                        (Some(id), _) => crate::drive::live::arrived(id, path),
                                        // Counted in its kept folder: a
                                        // folder of thousands is not a
                                        // thousand notifications.
                                        (None, Some(k)) => {
                                            crate::kept_folders::placed(&from, k, size)
                                        }
                                        (None, None) => {
                                            on_received(path, size, &from, top.as_deref())
                                        }
                                    })
                                },
                                modified,
                                replace: kept.as_ref().map(|k| k.top.as_path()),
                                guard: kept.as_ref().and_then(|k| k.guard.clone()),
                            },
                        )
                        .await
                        {
                            Ok(_) => {
                                // Placed and recorded (receive_file does it,
                                // so a superseded attempt still finishes).
                                drop(slot);
                            }
                            Err(e) => tracing::warn!("File transfer of {name} failed: {e}"),
                        }
                    })
                    .await;
            }
        }
        Ok(())
    }
}

/// Why another of the owner's computers' file is refused while Files is off
/// for it here (PC3): its sender says so, in place of waiting out the link.
pub(crate) const FILES_OFF_FOR_COMPUTER: &str = "Files is turned off for that computer here";

/// The transfer key a file share names (`payloadTransferInfo.key`), when it
/// names a valid one.
fn share_key(packet: &NetworkPacket) -> Option<String> {
    (packet.packet_type == "kdeconnect.share.request")
        .then(|| packet.body.get("payloadTransferInfo")?.get("key")?.as_str())
        .flatten()
        .filter(|key| is_transfer_key(key))
        .map(str::to_string)
}

/// Answer a packet the owner's permissions denied, when its sender waits for
/// an answer: a folder request is told why, so the phone does not wait on
/// silence, and another computer's file is refused by its key (PC3), so it
/// does not wait on the link for a stream that never comes. Every other
/// denied packet stays unanswered.
pub(crate) async fn answer_denied(packet: &NetworkPacket, sender: &dyn DeviceSender) {
    if let Some(key) = share_key(packet) {
        if crate::plugins::pair::is_computer_device(sender.device_id()) {
            refuse(sender, &key, FILES_OFF_FOR_COMPUTER).await;
        }
        return;
    }
    if packet.packet_type != FOLDER_FETCH {
        return;
    }
    let asked = packet
        .body
        .get("path")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let refused = Err("Files is turned off for this phone on the computer".to_string());
    crate::offers::answer_folder_request(sender, asked, &refused).await;
}

/// The phone asks for the folder at `path` below home, whole: held to the
/// remote browser's rules, then offered to it as the owner's folder sends
/// are. Always answered.
async fn handle_folder_fetch(packet: &NetworkPacket, sender: &dyn DeviceSender) {
    let asked = packet
        .body
        .get("path")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    // Every file would be fetched by a download, so a phone the desktop
    // cannot reach is told now, not promised a folder that never comes.
    let checked =
        can_reach(sender).and_then(|_| crate::plugins::file_browse::resolve_folder(asked));
    let refused = match checked {
        Err(reason) => reason,
        Ok((_, shown)) => match crate::state::state_dir() {
            // Offered and answered there, or refused and answered there.
            Ok(dir) => {
                let _ =
                    crate::offers::offer_folder_to(&dir, sender.device_id(), &shown, asked, sender)
                        .await;
                return;
            }
            Err(e) => format!("no state folder: {e}"),
        },
    };
    crate::offers::answer_folder_request(sender, asked, &Err(refused)).await;
}

/// A download the phone asked for: check it, then send the file from a task
/// of its own, or tell the phone why not.
async fn handle_fetch(packet: &NetworkPacket, sender: &dyn DeviceSender) {
    // Without a key there is nothing to address a refusal to.
    let Some(key) = packet
        .body
        .get("key")
        .and_then(|v| v.as_str())
        .filter(|k| is_transfer_key(k))
        .map(str::to_string)
    else {
        tracing::warn!("Download refused: no transfer key");
        return;
    };
    // A retry of this download replaces an attempt still running for it,
    // before plan_fetch takes a slot (T6a).
    let body = &packet.body;
    let running_key = match (
        body.get("offer").and_then(|v| v.as_str()),
        body.get("path").and_then(|v| v.as_str()),
    ) {
        (Some(offer), _) => format!("offer:{offer}"),
        (None, Some(path)) => format!("path:{}:{path}", sender.device_id()),
        (None, None) => format!("fetch:{}", uuid::Uuid::new_v4().simple()),
    };
    // The owner cancelled this file while it ran (C1): its retry is told so.
    if crate::transfers::take_cancelled(&running_key) {
        tracing::info!("Download refused: the owner cancelled it");
        refuse(sender, &key, crate::transfers::CANCELLED_HERE).await;
        return;
    }
    running().supersede(&running_key).await;
    send_planned(plan_fetch(&packet.body, sender), key, running_key, sender).await;
}

/// Send the file of a download that was planned, from a task of its own, or
/// tell the phone why not.
async fn send_planned(
    plan: std::result::Result<Fetch, String>,
    key: String,
    running_key: String,
    sender: &dyn DeviceSender,
) {
    match plan {
        Ok(fetch) => {
            tracing::info!("Sending {} to {}", fetch.path.display(), fetch.route);
            let tracker = crate::transfers::track(crate::transfers::Shown {
                key: running_key.clone(),
                direction: pocketdesk_core::local::transfers::Direction::ToPhone,
                device_id: phone_of(sender),
                name: fetch
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                folder: None,
                size: fetch.size,
            });
            let device = phone_of(sender);
            // At its start and end too (AC7 review): a queue of short
            // fetches never reaches the minute below.
            crate::offers::keep_device_alive(&device);
            running()
                .spawn(running_key, async move {
                    let _slot = fetch.slot;
                    // An offer being fetched stays while bytes go (N6 review),
                    // and so do the phone's others, queued behind it (AC7).
                    let mut shown = tracker.progress();
                    let alive = fetch.offer.clone();
                    let busy = device.clone();
                    let mut touched = std::time::Instant::now();
                    let progress = move |sent: u64| {
                        shown(sent);
                        if touched.elapsed() >= std::time::Duration::from_secs(60) {
                            if let Some(id) = &alive {
                                crate::offers::keep_alive(id);
                            }
                            crate::offers::keep_device_alive(&busy);
                            touched = std::time::Instant::now();
                        }
                    };
                    let sent = match fetch.file {
                        Some(file) => {
                            send_open_file(fetch.route, &key, file.into(), progress).await
                        }
                        None => send_file_counted(fetch.route, &key, &fetch.path, progress).await,
                    };
                    crate::offers::keep_device_alive(&device);
                    drop(tracker);
                    match &sent {
                        Ok(size) => {
                            tracing::info!("File sent: {} ({size} bytes)", fetch.path.display())
                        }
                        Err(e) => tracing::warn!("Sending {} failed: {e}", fetch.path.display()),
                    }
                    if let Some(id) = fetch.offer {
                        crate::offers::finish(&id, sent.map(|_| ()).map_err(|e| e.to_string()));
                    }
                })
                .await;
        }
        Err(reason) => {
            tracing::warn!("Download refused: {reason}");
            refuse(sender, &key, &reason).await;
        }
    }
}

/// What a phone asks of a folder it keeps the same on both sides: what is in
/// it here, what some files hold, or one file's bytes. The first two are
/// text, sent as a file is.
async fn handle_keep_fetch(packet: &NetworkPacket, sender: &dyn DeviceSender) {
    use pocketdesk_core::protocol::kept::{Asked, Listing, asked_of};
    let Some(key) = packet
        .body
        .get("key")
        .and_then(|v| v.as_str())
        .filter(|k| is_transfer_key(k))
        .map(str::to_string)
    else {
        tracing::warn!("A kept folder's fetch refused: no transfer key");
        return;
    };
    let config = crate::events::current_config();
    let deletes = config.kept_folders_allow_delete;
    let asked = match asked_of(&packet.body) {
        Ok((folder_id, asked)) => {
            let device = sender.device_id().to_string();
            on_disk(move || {
                crate::kept_folders::both_of(&device, &folder_id, &config)
                    .map(|id| (id, folder_id, asked))
            })
            .await
        }
        Err(reason) => Err(reason),
    };
    let (id, folder_id, asked) = match asked {
        Ok(asked) => asked,
        Err(reason) => {
            tracing::warn!("A kept folder's fetch refused: {reason}");
            refuse(sender, &key, &reason).await;
            return;
        }
    };
    if let Asked::File(path) = &asked {
        let running_key = format!("keep:{}:{folder_id}:{}", sender.device_id(), path.join("/"));
        if crate::transfers::take_cancelled(&running_key) {
            refuse(sender, &key, crate::transfers::CANCELLED_HERE).await;
            return;
        }
        running().supersede(&running_key).await;
        let path = path.clone();
        let found = on_disk(move || {
            let id = id.ok_or("no such kept folder here")?;
            crate::kept_both::file(&id, &path)
        })
        .await;
        let plan = found.and_then(|(path, file, size)| {
            let reach = reach(sender, asked_port(&packet.body))?;
            let slot = transfer_slots().take(sender.device_id())?;
            if size > MAX_FILE_BYTES {
                return Err("the file is larger than 8 GB".to_string());
            }
            fits_the_road(sender, size)?;
            Ok(Fetch {
                route: route(reach, sender)?,
                path,
                file: Some(file),
                size,
                offer: None,
                slot,
            })
        });
        send_planned(plan, key, running_key, sender).await;
        return;
    }
    let plan = reach(sender, asked_port(&packet.body)).and_then(|reach| {
        let slot = transfer_slots().take(sender.device_id())?;
        Ok((route(reach, sender)?, slot))
    });
    let (route, slot) = match plan {
        Ok(plan) => plan,
        Err(reason) => {
            refuse(sender, &key, &reason).await;
            return;
        }
    };
    // Beside the phone's link, which a walk of a large folder must not hold
    // up.
    tokio::spawn(async move {
        let _slot = slot;
        if let (Asked::Hash(paths), Some(id)) = (&asked, &id) {
            // Goes on past the wait: the phone asks again for the rest.
            let reading = tokio::task::spawn_blocking({
                let (id, paths) = (id.clone(), paths.clone());
                move || crate::kept_both::read_all(&id, &paths)
            });
            let _ = tokio::time::timeout(crate::kept_both::HASH_WAIT, reading).await;
        }
        let listing = tokio::task::spawn_blocking(move || match (&id, &asked) {
            (Some(id), Asked::Hash(paths)) => crate::kept_both::listed(id, paths, deletes),
            (Some(id), _) => crate::kept_both::list(id, deletes),
            // None here yet: nothing is there, and nothing was missed.
            (None, _) => Listing {
                whole: true,
                deletes,
                ..Listing::default()
            },
        })
        .await;
        let Ok(listing) = listing else { return };
        let text = listing.text();
        let mut reader = text.as_bytes();
        match send_reader(route, &key, &mut reader, text.len() as u64).await {
            Ok(_) => tracing::info!("A kept folder's list sent ({} files)", listing.files.len()),
            Err(e) => tracing::warn!("A kept folder's list was not sent: {e}"),
        }
    });
}

/// Disk work for a packet, off the threads the links run on.
async fn on_disk<T: Send + 'static>(
    work: impl FnOnce() -> std::result::Result<T, String> + Send + 'static,
) -> std::result::Result<T, String> {
    tokio::task::spawn_blocking(work)
        .await
        .unwrap_or_else(|e| Err(e.to_string()))
}

/// The port a phone's request says it listens on, if it says one.
fn asked_port(body: &serde_json::Value) -> Option<u16> {
    body.get("port")
        .and_then(|v| v.as_u64())
        .and_then(|p| u16::try_from(p).ok())
        .filter(|p| *p != 0)
}

/// A download that passed every check, holding its transfer slot.
struct Fetch {
    /// How the bytes reach the phone that asked.
    route: Route,
    path: PathBuf,
    /// The file itself, when it was opened as it was checked.
    file: Option<std::fs::File>,
    size: u64,
    /// The desktop app's send this download answers, if any.
    offer: Option<String>,
    slot: TransferSlot,
}

fn plan_fetch(
    body: &serde_json::Value,
    sender: &dyn DeviceSender,
) -> std::result::Result<Fetch, String> {
    let reach = reach(sender, asked_port(body))?;
    // Taken before an offer is redeemed, so a busy desktop does not spend
    // one of the phone's tries.
    let slot = transfer_slots().take(sender.device_id())?;
    let (path, size, offer) = if let Some(path) = body.get("path").and_then(|v| v.as_str()) {
        // A file by its path is browsing this computer (M2b): the same
        // permission as listing a folder, beyond Files, which the packet's
        // gate checked for the desktop's offers.
        if !crate::plugins::pair::permits(sender.device_id(), "kdeconnect.filebrowse.request") {
            return Err("browsing this computer's files is off for this phone".to_string());
        }
        let (path, size) = crate::plugins::file_browse::resolve_file(path)?;
        (path, size, None)
    } else if let Some(id) = body.get("offer").and_then(|v| v.as_str()) {
        let path = crate::offers::redeem(id, &phone_of(sender))?;
        // A file of a folder the phone asked for is held to the browser's
        // rules again now, not only when the folder was walked.
        if let Some(within) = crate::offers::asked_within(id)
            && let Err(reason) = crate::plugins::file_browse::still_within(&path, &within)
        {
            crate::offers::fail(id, reason.clone());
            return Err(reason);
        }
        let Some(size) = std::fs::metadata(&path)
            .ok()
            .filter(|m| m.is_file())
            .map(|m| m.len())
        else {
            let reason = "the file is no longer there";
            crate::offers::fail(id, reason.to_string());
            return Err(reason.to_string());
        };
        (path, size, Some(id.to_string()))
    } else {
        return Err("no file named".to_string());
    };
    if size > MAX_FILE_BYTES {
        let reason = "the file is larger than 8 GB";
        if let Some(id) = &offer {
            crate::offers::fail(id, reason.to_string());
        }
        return Err(reason.to_string());
    }
    if let Err(reason) = fits_the_road(sender, size) {
        if let Some(id) = &offer {
            crate::offers::fail(id, reason.clone());
        }
        return Err(reason);
    }
    // Last, after every check that can refuse: at home it reads this
    // desktop's certificate.
    let route = match route(reach, sender) {
        Ok(route) => route,
        Err(reason) => {
            if let Some(id) = &offer {
                crate::offers::fail(id, reason.clone());
            }
            return Err(reason);
        }
    };
    Ok(Fetch {
        route,
        path,
        file: None,
        size,
        offer,
        slot,
    })
}

/// How a transfer reaches the phone.
pub(crate) enum Route {
    /// Dial it back at home, inside the transfer's TLS (phase C).
    Dial {
        to: SocketAddr,
        tls: std::sync::Arc<tokio_rustls::rustls::ClientConfig>,
    },
    /// A stream on the phone's own control connection, by the internet road
    /// (2c): iroh proved both keys, and nothing dials back across a NAT.
    Link(std::sync::Arc<dyn OpenLinkStream>),
    /// By the Bluetooth road: a transfer link the phone opens when asked,
    /// inside the transfer's TLS (`bluetooth::BluetoothLinks`), which keeps
    /// its own deadlines (its turn, the phone's link, the TLS).
    Bluetooth(std::sync::Arc<dyn OpenLinkStream>),
    /// A stream another of the owner's computers opened on this one's link
    /// to it (2h), its key line already read: that end presented the key.
    Arrived(std::sync::Mutex<Option<Box<dyn TransferIo>>>),
}

impl std::fmt::Display for Route {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Dial { to, .. } => write!(f, "{to}"),
            Self::Link(_) => f.write_str("the phone's link by the internet road"),
            Self::Bluetooth(_) => f.write_str("the phone's Bluetooth link"),
            Self::Arrived(_) => f.write_str("the link to the other computer"),
        }
    }
}

impl Route {
    pub(crate) fn dial(
        to: SocketAddr,
        tls: std::sync::Arc<tokio_rustls::rustls::ClientConfig>,
    ) -> Self {
        Self::Dial { to, tls }
    }

    /// The stream another computer opened for a transfer (2h).
    pub(crate) fn arrived(stream: Box<dyn TransferIo>) -> Self {
        Self::Arrived(std::sync::Mutex::new(Some(stream)))
    }

    /// Whether this end presents the key: it does on a stream it opened.
    fn presents_key(&self) -> bool {
        !matches!(self, Self::Arrived(_))
    }

    /// Open the transfer's stream: the first thing written on it is the key,
    /// by whichever end opened it.
    async fn open(&self) -> Result<Box<dyn TransferIo>> {
        match self {
            Self::Arrived(stream) => stream
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
                .ok_or_else(|| io_error("open", "the stream was used")),
            Self::Dial { to, tls } => Ok(Box::new(dial_transfer(*to, tls.clone()).await?)),
            Self::Link(link) => tokio::time::timeout(CONNECT_TIMEOUT, link.open())
                .await
                .map_err(|_| io_error("open", "timed out"))?
                .map_err(|e| io_error("open", e)),
            Self::Bluetooth(link) => link.open().await.map_err(|e| io_error("open", e)),
        }
    }
}

/// Where a request from `sender` that named `port` (or none) can be
/// answered, before the checks that can refuse it: a port means dialing the
/// phone back at home; none, a stream on its link by the internet road.
pub(crate) enum Reach {
    Dial(IpAddr, u16),
    Link(std::sync::Arc<dyn OpenLinkStream>),
}

pub(crate) fn reach(
    sender: &dyn DeviceSender,
    port: Option<u16>,
) -> std::result::Result<Reach, String> {
    reach_with(sender, port, crate::events::current_config().internet_files)
}

/// [`reach`] with `internet_files` given. It holds the internet road only:
/// "Files over the internet" does not gate the Bluetooth road, whose size
/// rule is [`fits_the_road`].
fn reach_with(
    sender: &dyn DeviceSender,
    port: Option<u16>,
    internet_files: bool,
) -> std::result::Result<Reach, String> {
    match (sender.link_streams(), port) {
        (Some(link), None) => {
            if !internet_files && !sender.nearby_by_radio() {
                return Err("files over the internet road are off on this computer".to_string());
            }
            Ok(Reach::Link(link))
        }
        (Some(_), Some(_)) => {
            Err("nothing connects back on this road: ask without a port".to_string())
        }
        (None, Some(port)) => Ok(Reach::Dial(dial_back(sender)?, port)),
        (None, None) => Err("no usable port".to_string()),
    }
}

/// Whether files can reach the phone behind `sender`: a connection with an
/// address to dial back, a link by the internet road while `internet_files`
/// is on (2c), or a link by the Bluetooth road.
pub(crate) fn files_reach(sender: &dyn DeviceSender) -> bool {
    files_reach_with(sender, crate::events::current_config().internet_files)
}

/// [`files_reach`] with `internet_files` given.
fn files_reach_with(sender: &dyn DeviceSender, internet_files: bool) -> bool {
    sender.peer_addr().is_some()
        || (sender.link_streams().is_some() && (internet_files || sender.nearby_by_radio()))
}

/// Why a file is not moved over the Bluetooth road: it is over
/// [`TRANSFER_MAX`], and a slow radio link is for a note or a photo. The
/// phone shows it.
///
/// [`TRANSFER_MAX`]: pocketdesk_core::protocol::bluetooth::TRANSFER_MAX
pub(crate) const WAITS_FOR_WIFI: &str = "over 8 MiB over Bluetooth: the file waits for Wi-Fi";

/// Whether a transfer of `size` bytes may go on `sender`'s road: at most
/// [`TRANSFER_MAX`] on the Bluetooth road (the link that proves the phone
/// near by radio), any size on the others.
///
/// [`TRANSFER_MAX`]: pocketdesk_core::protocol::bluetooth::TRANSFER_MAX
pub(crate) fn fits_the_road(
    sender: &dyn DeviceSender,
    size: u64,
) -> std::result::Result<(), String> {
    if sender.nearby_by_radio() && size > pocketdesk_core::protocol::bluetooth::TRANSFER_MAX {
        return Err(WAITS_FOR_WIFI.to_string());
    }
    Ok(())
}

/// Whether files can reach the phone behind `sender` at all: a folder it
/// asks for is fetched file by file.
fn can_reach(sender: &dyn DeviceSender) -> std::result::Result<(), String> {
    if sender.link_streams().is_some() {
        return reach(sender, None).map(|_| ());
    }
    dial_back(sender).map(|_| ())
}

/// The route for `reach`: at home with the transfer's TLS; on the internet
/// road with the iroh key the link proved, held to the one the phone
/// registered at home; on the Bluetooth road with the TLS key the link
/// proved, held to the bound one, and the link runs the transfer's TLS.
pub(crate) fn route(reach: Reach, sender: &dyn DeviceSender) -> std::result::Result<Route, String> {
    match reach {
        Reach::Dial(ip, port) => Ok(Route::dial(
            SocketAddr::new(ip, port),
            transfer_tls(sender)?,
        )),
        Reach::Link(link) => {
            let Some(key) = sender.peer_key() else {
                return Err("the phone's connection proved no key".to_string());
            };
            crate::plugins::pair::may_transfer(sender.device_id(), &key)?;
            if sender.nearby_by_radio() {
                // One transfer link at a time per phone (RFCOMM): told at
                // once, so the phone can try again, not left waiting.
                if crate::bluetooth::transfer_busy(sender.device_id()) {
                    return Err(crate::bluetooth::ONE_AT_A_TIME.to_string());
                }
                return Ok(Route::Bluetooth(link));
            }
            Ok(Route::Link(link))
        }
    }
}

/// This desktop's side of a transfer's TLS with the phone behind `sender`
/// (phase C): this desktop's certificate, and the phone must present the
/// key its control connection proved. A connection that proved none gets
/// no transfer.
pub(crate) fn transfer_tls(
    sender: &dyn DeviceSender,
) -> std::result::Result<std::sync::Arc<tokio_rustls::rustls::ClientConfig>, String> {
    let Some(key @ pocketdesk_core::streaming::PeerKey::Tls(phone)) = sender.peer_key() else {
        return Err("the phone's connection proved no key".to_string());
    };
    crate::plugins::pair::may_transfer(sender.device_id(), &key)?;
    Ok(desktop_certs()?.transfer_client_config(phone))
}

/// This desktop's identity, read once: the one its control channel and
/// stream present (loaded at start by the service from the same folder).
pub(crate) fn desktop_certs()
-> std::result::Result<std::sync::Arc<pocketdesk_core::streaming::transport::CertManager>, String> {
    use pocketdesk_core::streaming::transport::CertManager;
    static CERTS: std::sync::Mutex<Option<std::sync::Arc<CertManager>>> =
        std::sync::Mutex::new(None);
    let mut cached = CERTS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(certs) = cached.as_ref() {
        return Ok(certs.clone());
    }
    let dir = crate::state::state_dir()
        .map_err(|e| e.to_string())?
        .join("certs");
    let certs = std::sync::Arc::new(
        CertManager::load_or_create(&dir)
            .map_err(|e| format!("this desktop's certificate: {e}"))?,
    );
    *cached = Some(certs.clone());
    Ok(certs)
}

/// Dial the phone at `to` and open the transfer's TLS.
async fn dial_transfer(
    to: SocketAddr,
    tls: std::sync::Arc<tokio_rustls::rustls::ClientConfig>,
) -> Result<tokio_rustls::client::TlsStream<tokio::net::TcpStream>> {
    let tcp = tokio::time::timeout(CONNECT_TIMEOUT, tokio::net::TcpStream::connect(to))
        .await
        .map_err(|_| io_error("connect", "timed out"))?
        .map_err(|e| io_error("connect", e))?;
    let name = tokio_rustls::rustls::pki_types::ServerName::IpAddress(to.ip().into());
    transfer_tls_on(tcp, name, tls).await
}

/// Open the transfer's TLS (phase C) on `stream`, this desktop the client:
/// `tls` ([`transfer_tls`]) holds the phone to the key its control
/// connection proved, and the phone must speak the transfer protocol.
/// `name` is not checked (the pinned key is). The home road runs it on the
/// connection it dials, the Bluetooth road on the phone's transfer link.
pub(crate) async fn transfer_tls_on<S>(
    stream: S,
    name: tokio_rustls::rustls::pki_types::ServerName<'static>,
    tls: std::sync::Arc<tokio_rustls::rustls::ClientConfig>,
) -> Result<tokio_rustls::client::TlsStream<S>>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let stream = tokio::time::timeout(
        CONNECT_TIMEOUT,
        tokio_rustls::TlsConnector::from(tls).connect(name, stream),
    )
    .await
    .map_err(|_| io_error("tls", "timed out"))?
    .map_err(|e| io_error("tls", e))?;
    if stream.get_ref().1.alpn_protocol() != Some(pocketdesk_core::protocol::ALPN_TRANSFER) {
        return Err(io_error(
            "tls",
            "the phone does not speak the transfer protocol",
        ));
    }
    Ok(stream)
}

/// The phone behind `sender`: a connection goes by its device's id (phase B).
fn phone_of(sender: &dyn DeviceSender) -> String {
    sender.device_id().to_string()
}

/// The answer to a fetch that gets nothing: `key`'s, with the `reason`.
pub(crate) fn refusal(key: &str, reason: &str) -> NetworkPacket {
    NetworkPacket::new(FETCH_REFUSED).with_body(serde_json::json!({ "key": key, "reason": reason }))
}

pub(crate) async fn refuse(sender: &dyn DeviceSender, key: &str, reason: &str) {
    if let Err(e) = sender.send_packet(&refusal(key, reason)).await {
        tracing::debug!("Could not tell the phone the download was refused: {e}");
    }
}

/// Send the file at `path` to the phone by `route`, and return its size
/// once the phone says it saved it (the tests'; the server counts its
/// progress, [`send_file_counted`]).
#[cfg(test)]
pub(crate) async fn send_file_to(route: Route, key: &str, path: &Path) -> Result<u64> {
    send_file_counted(route, key, path, |_| {}).await
}

/// [`send_file_to`], telling `progress` how much of the file the phone has
/// (C1).
pub(crate) async fn send_file_counted(
    route: Route,
    key: &str,
    path: &Path,
    progress: impl FnMut(u64),
) -> Result<u64> {
    let file = tokio::fs::File::open(path)
        .await
        .map_err(|e| io_error("open", e))?;
    send_open_file(route, key, file, progress).await
}

/// [`send_file_counted`] for a `file` already open.
async fn send_open_file(
    route: Route,
    key: &str,
    mut file: tokio::fs::File,
    progress: impl FnMut(u64),
) -> Result<u64> {
    let size = file
        .metadata()
        .await
        .map_err(|e| io_error("open", e))?
        .len();
    if size > MAX_FILE_BYTES {
        return Err(io_error("send", "larger than 8 GB"));
    }
    send_reader_counted(route, key, &mut file, size, progress).await
}

/// Open `route`, present `key`, and send `size` bytes of `reader` with the
/// resumable transfer (T6a): from where the phone's partial copy ends, if it
/// has one of this file, then the whole file's hash; the result is the
/// phone's status byte. A reader that ends early (the file shrank) fails the
/// send.
pub(crate) async fn send_reader<R: tokio::io::AsyncRead + Unpin>(
    route: Route,
    key: &str,
    reader: &mut R,
    size: u64,
) -> Result<u64> {
    send_reader_counted(route, key, reader, size, |_| {}).await
}

/// [`send_reader`], telling `progress` how much the phone has.
async fn send_reader_counted<R: tokio::io::AsyncRead + Unpin>(
    route: Route,
    key: &str,
    reader: &mut R,
    size: u64,
    progress: impl FnMut(u64),
) -> Result<u64> {
    let mut stream = route.open().await?;
    if route.presents_key() {
        present_key(&mut stream, key).await?;
    }
    let from = transfer::send(reader, size, &mut stream, Pace::DEFAULT, progress)
        .await
        .map_err(|e| io_error("send", e))?;
    if from > 0 {
        tracing::info!("The phone had {from} of {size} bytes; sent the rest");
    }
    Ok(size)
}

async fn present_key<S: tokio::io::AsyncWrite + Unpin>(stream: &mut S, key: &str) -> Result<()> {
    stream
        .write_all(format!("{key}\n").as_bytes())
        .await
        .map_err(|e| io_error("write", e))?;
    stream.flush().await.map_err(|e| io_error("write", e))
}

/// The files this computer asked phones for and has not had yet (O7
/// review): each ask is one file to come from that phone within ten
/// minutes, so it is not put on the clipboard as one sent unasked.
#[derive(Debug, Default)]
pub(crate) struct Asked {
    asks: Vec<(String, std::time::Instant)>,
}

impl Asked {
    /// How long an ask waits for its file.
    const FOR: Duration = Duration::from_secs(600);

    /// `device` was asked for a file at `now`.
    pub(crate) fn note(&mut self, device: &str, now: std::time::Instant) {
        self.asks
            .retain(|(_, at)| now.duration_since(*at) < Self::FOR);
        self.asks.push((device.to_string(), now));
    }

    /// Whether a file from `device` at `now` answers an ask: the oldest
    /// still waiting is taken.
    pub(crate) fn take(&mut self, device: &str, now: std::time::Instant) -> bool {
        self.asks
            .retain(|(_, at)| now.duration_since(*at) < Self::FOR);
        match self.asks.iter().position(|(d, _)| d == device) {
            Some(i) => {
                self.asks.remove(i);
                true
            }
            None => false,
        }
    }
}

/// The asks made.
pub(crate) fn asked() -> &'static std::sync::Mutex<Asked> {
    static ASKED: std::sync::Mutex<Asked> = std::sync::Mutex::new(Asked { asks: Vec::new() });
    &ASKED
}

/// Tell the owner a file arrived: a desktop notification, and a row in the
/// received-files list the desktop app shows (roadmap F7).
/// A file from `from` was saved at `path`; `top` is the folder of the
/// folder send (T6b) it belongs to, if it does. It is listed for the
/// desktop app and announced.
pub(crate) fn on_received(path: &Path, size: u64, from: &str, top: Option<&Path>) {
    let Ok(dir) = crate::state::state_dir() else {
        return;
    };
    // A file this computer asked the phone for (O7 review): the Phone
    // page's Save, a recent photo, a photo taken.
    let asked = top.is_none()
        && asked()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take(from, std::time::Instant::now());
    let Some((summary, body)) = received_in(&dir, path, size, from, top) else {
        return;
    };
    // O7: an image sent on its own, not asked for, also goes onto the
    // clipboard, with the switch on and from a device allowed the
    // clipboard; the clipboard is not held by a pause (K2a).
    if top.is_none()
        && !asked
        && crate::events::current_config().received_images_clipboard
        && crate::clipboard_push::may_set_clipboard(from)
    {
        crate::plugins::clipboard::put_received_image(path.to_path_buf(), size, from.to_string());
    }
    if top.is_none() {
        crate::scan_text::arrived(path, size);
    }
    // Paused (K2a): listed on the Files page, not announced (its name
    // could show on a shared screen).
    if crate::paused::now() {
        tracing::info!("A file arrived while paused; it is on the Files page");
        return;
    }
    std::thread::spawn(move || {
        if !crate::platform::notify(summary, &body, Duration::from_secs(8)) {
            tracing::info!("{summary} — {body}");
        }
    });
}

/// List a received file in `state_dir`, and the notification to show for
/// it, if any. A folder send's files make one row for the folder, and only
/// its first file is announced: a folder of a thousand files is not a
/// thousand notifications.
fn received_in(
    state_dir: &Path,
    path: &Path,
    size: u64,
    from: &str,
    top: Option<&Path>,
) -> Option<(&'static str, String)> {
    use pocketdesk_core::local::received::{self, ReceivedFile};
    let name_of = |p: &Path| {
        p.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    // A folder at a drive's root has no name of its own: its path then.
    let parent_name = |p: &Path| {
        p.parent()
            .map(|parent| {
                let name = name_of(parent);
                if name.is_empty() {
                    parent.display().to_string()
                } else {
                    name
                }
            })
            .unwrap_or_default()
    };
    // Transfers run concurrently; the list is read, changed and replaced.
    static LIST: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = LIST.lock().unwrap_or_else(|e| e.into_inner());
    let now = pocketdesk_core::local::pin::now_unix();
    match top {
        None => {
            let name = name_of(path);
            let entry = ReceivedFile {
                name: name.clone(),
                path: path.display().to_string(),
                size,
                received_unix: now,
                from: from.to_string(),
            };
            if let Err(e) = received::record(state_dir, entry) {
                tracing::warn!("Could not record the received file: {e}");
            }
            crate::events::emit(
                "file_received",
                Some(from),
                serde_json::json!({ "size": size, "key": received::path_key(&path.display().to_string()) }),
                serde_json::json!({ "name": name }),
            );
            Some((
                "Pocketdesk: file received",
                format!("{name} ({}) is in {}.", human_size(size), parent_name(path)),
            ))
        }
        Some(top) => {
            let folder = name_of(top);
            let entry = ReceivedFile {
                name: format!("{folder}/"),
                path: top.display().to_string(),
                size,
                received_unix: now,
                from: from.to_string(),
            };
            let added = received::add_to_folder(state_dir, entry);
            // A folder is one event, as it is one notification: a folder of
            // a thousand files would otherwise be a thousand hooks.
            if matches!(added, Ok(true)) {
                crate::events::emit(
                    "file_received",
                    Some(from),
                    serde_json::json!({ "folder": true, "key": received::path_key(&top.display().to_string()) }),
                    serde_json::json!({ "name": format!("{folder}/") }),
                );
            }
            match added {
                Ok(true) => Some((
                    "Pocketdesk: folder arriving",
                    format!("{folder} is arriving in {}.", parent_name(top)),
                )),
                Ok(false) => None,
                Err(e) => {
                    tracing::warn!("Could not record the received file: {e}");
                    None
                }
            }
        }
    }
}

/// `2_100_000` -> "2.0 MB".
fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

/// A transfer key as the phone makes it: 32 hex digits (a random UUID).
pub(crate) fn is_transfer_key(key: &str) -> bool {
    key.len() == 32 && key.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Whether the desktop may connect back to a phone at `ip`: not itself
/// (a loopback peer means a local proxy such as `adb reverse`, and the
/// phone's port would name a service on this machine), and not an address
/// that is no single host or is the link-local range (cloud metadata).
/// The address a download to `sender` would be dialed at, or why there is
/// none: the desktop dials the transport's peer, and only a real one.
fn dial_back(sender: &dyn DeviceSender) -> std::result::Result<IpAddr, String> {
    let ip = sender
        .peer_addr()
        .map(|a| a.ip())
        .ok_or("downloads need the local network connection")?;
    if !dialable(ip) {
        return Err(format!("will not connect back to {ip}"));
    }
    Ok(ip)
}

pub(crate) fn dialable(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            !(v4.is_loopback()
                || v4.is_unspecified()
                || v4.is_link_local()
                || v4.is_multicast()
                || v4.is_broadcast())
        }
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => dialable(IpAddr::V4(v4)),
            None => {
                !(v6.is_loopback()
                    || v6.is_unspecified()
                    || v6.is_multicast()
                    || v6.is_unicast_link_local())
            }
        },
    }
}

/// A file name from the phone made safe to create in the downloads folder:
/// only its last path component, without characters Windows or the shell
/// treat specially, never a reserved device name, never hidden, and short.
/// The phone chooses this text, so it must never name a path.
pub fn safe_file_name(raw: &str) -> String {
    let last = raw.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = last
        .chars()
        .filter(|c| {
            !c.is_control()
                && !pocketdesk_core::protocol::kdeconnect::is_invisible_format(*c)
                && !matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*')
        })
        .collect();
    let mut name = fit_name(trim_name(&cleaned));
    if name.is_empty() {
        name = "shared_file".to_string();
    }
    if is_reserved_name(&name) {
        name.insert(0, '_');
    }
    name
}

/// Leading dots would hide the file (or make "." and ".."); trailing dots
/// and spaces are dropped by Windows, which could make two names one.
fn trim_name(name: &str) -> &str {
    name.trim_start_matches(['.', ' '])
        .trim_end_matches(['.', ' '])
}

/// At most [`MAX_NAME_BYTES`], keeping a short extension: a long name loses
/// the end of its stem, not what opens it.
fn fit_name(name: &str) -> String {
    if name.len() <= MAX_NAME_BYTES {
        return name.to_string();
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 && name.len() - i <= 16 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    let budget = MAX_NAME_BYTES - ext.len();
    let mut cut = String::new();
    for c in stem.chars() {
        if cut.len() + c.len_utf8() > budget {
            break;
        }
        cut.push(c);
    }
    format!("{}{ext}", trim_name(&cut))
}

/// Windows device names, which name a device in any folder and with any
/// extension: CON, PRN, AUX, NUL, CONIN$, CONOUT$, COM0-9 and LPT0-9
/// (superscript digits too), ignoring case and spaces before the dot.
pub(crate) fn is_reserved_name(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end_matches(' ')
        .to_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return true;
    }
    let mut chars = stem.chars();
    let prefix: String = chars.by_ref().take(3).collect();
    let digit = chars.next();
    (prefix == "COM" || prefix == "LPT")
        && chars.next().is_none()
        && digit.is_some_and(|d| d.is_ascii_digit() || matches!(d, '¹' | '²' | '³'))
}

/// Create a new file for `name` in `dir` that did not exist before:
/// `name`, else `name (1)`, `name (2)`… before the extension. Created
/// exclusively, so an existing file is never overwritten.
async fn create_unique(dir: &Path, name: &str) -> Result<(PathBuf, tokio::fs::File)> {
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    for n in 0..1000 {
        let candidate = if n == 0 {
            dir.join(name)
        } else {
            dir.join(format!("{stem} ({n}){ext}"))
        };
        match tokio::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
            .await
        {
            Ok(file) => return Ok((candidate, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(io_error("create_file", e)),
        }
    }
    Err(PocketdeskError::Io {
        operation: "create_file",
        detail: format!("too many files named like {name}"),
    })
}

/// Mark a received file as coming from another computer, so Windows warns
/// before running it, as it does for a browser download.
#[cfg(windows)]
fn mark_of_the_web(path: &Path) {
    let mut stream = path.as_os_str().to_owned();
    stream.push(":Zone.Identifier");
    if let Err(e) = std::fs::write(stream, "[ZoneTransfer]\r\nZoneId=3\r\n") {
        tracing::warn!("Could not mark {} as downloaded: {e}", path.display());
    }
}

#[cfg(not(windows))]
fn mark_of_the_web(_path: &Path) {}

/// A file a phone is sending: where it goes, and what names its partial
/// copy between attempts.
struct Incoming<'a> {
    /// The folder the finished file goes to (Downloads).
    dir: &'a Path,
    name: &'a str,
    /// The size the request announced.
    size: u64,
    /// The phone sending it.
    device: &'a str,
    /// The phone's id for the file; without one the transfer cannot resume.
    source: Option<&'a str>,
    store: &'a Store,
    /// How much unfinished work is kept; an age of 0 keeps none.
    limits: pocketdesk_core::protocol::partials::Limits,
    /// Told how much of the file this end has as it arrives (C1).
    progress: Box<dyn FnMut(u64) + Send>,
    /// Told where the file went once it is in place (the notification and
    /// the received list), before the phone hears "saved".
    on_saved: Box<dyn FnOnce(&Path) + Send>,
    /// The date the file was last changed where it came from (K1), set
    /// once it is in place; none keeps the arrival's.
    modified: Option<std::time::SystemTime>,
    /// A kept folder's file replaces its older copy of the same name, and
    /// is checked to land inside this folder (the kept folder itself); any
    /// other file never overwrites one (`name (1)`).
    replace: Option<&'a Path>,
    /// For a folder kept the same on both: what it may replace, looked at
    /// again and put aside right before the file goes in.
    guard: Option<crate::kept_folders::Guard>,
}

/// Reach the phone by `route` and receive one file with the resumable
/// transfer (T6a), continuing a partial copy an earlier attempt left. The
/// file goes into `dir` under a name no file has yet, and the phone hears
/// "saved" only once it is there. A connection that breaks keeps what
/// arrived for the next attempt (when the file has a source id and
/// unfinished files are kept); anything else leaves nothing behind.
async fn receive_file(route: Route, key: &str, incoming: Incoming<'_>) -> Result<PathBuf> {
    let Incoming {
        dir,
        name,
        size,
        device,
        source,
        store,
        limits,
        progress,
        on_saved,
        modified,
        replace,
        guard,
    } = incoming;
    if size == 0 || size > MAX_FILE_BYTES {
        return Err(io_error(
            "receive",
            format!("refused a file of declared size {size}"),
        ));
    }
    let resumable = limits.max_age_secs > 0 && source.is_some();
    // Without a source id the partial is this attempt's alone.
    let source = source
        .map(str::to_string)
        .unwrap_or_else(|| uuid::Uuid::new_v4().simple().to_string());
    std::fs::create_dir_all(store.dir()).map_err(|e| io_error("create_dir", e))?;
    let location = format!("{}.part", Store::id(device, &source));
    let part_path = store.dir().join(&location);
    if let Some(placing) = Placing::of(&part_path, dir, name) {
        return confirm_placed(route, key, size, &part_path, placing).await;
    }
    // In use before the sweep, so the sweep keeps this transfer's own part.
    let in_use_guard = InUse::new(&location);
    sweep_partials(store, limits);
    let record = store
        .get(device, &source)
        .filter(|_| resumable && part_path.exists());
    let have = record.as_ref().map(|r| Have {
        size: r.size,
        committed: r.committed,
    });
    let created_unix = record
        .as_ref()
        .map_or_else(pocketdesk_core::local::pin::now_unix, |r| r.created_unix);
    let mut file = tokio::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&part_path)
        .await
        .map_err(|e| io_error("create_file", e))?;
    let forget = || {
        store.remove(device, &source);
        let _ = std::fs::remove_file(&part_path);
    };

    let mut stream = match route.open().await {
        Ok(stream) => stream,
        Err(e) => {
            drop(file);
            if !resumable {
                forget();
            }
            return Err(e);
        }
    };
    if route.presents_key() {
        present_key(&mut stream, key).await?;
    }
    tracing::info!("Receiving {name} from {route} ({size} bytes)");
    // What the computer offered this phone waits while it sends (AC7): it
    // moves one file at a time.
    crate::offers::keep_device_alive(device);
    let mut touched = std::time::Instant::now();
    let outcome = transfer::receive_counted(
        &mut stream,
        &mut file,
        have,
        Some(size),
        MAX_FILE_BYTES,
        Pace::DEFAULT,
        |size, committed| {
            if touched.elapsed() >= std::time::Duration::from_secs(60) {
                crate::offers::keep_device_alive(device);
                touched = std::time::Instant::now();
            }
            if resumable {
                let record = Record {
                    device: device.to_string(),
                    source: source.clone(),
                    name: name.to_string(),
                    size,
                    committed,
                    created_unix,
                    location: location.clone(),
                };
                if let Err(e) = store.put(&record) {
                    tracing::warn!("Could not record the unfinished file: {e}");
                }
            }
        },
        progress,
    )
    .await;
    drop(file);
    match outcome {
        Ok(offset) => {
            if offset > 0 {
                tracing::info!("Continued {name} from {offset} of {size} bytes");
            }
            // Its own task: a retry that supersedes this attempt (the phone
            // gave up waiting while a large copy ran) must not stop the move
            // half way, nor leave the record of a file already in Downloads.
            // The retry finds it by `placing`.
            let placing = Placing::begin(&part_path, dir, name);
            let completion = tokio::spawn({
                let part_path = part_path.clone();
                let dir = dir.to_path_buf();
                let name = name.to_string();
                let records = Store::new(store.dir().to_path_buf());
                let device = device.to_string();
                let source = source.clone();
                let replace = replace.map(Path::to_path_buf);
                async move {
                    let _in_use = in_use_guard;
                    let began = std::time::Instant::now();
                    let placed = match &replace {
                        Some(top) => {
                            place_replacing(&part_path, &dir, &name, modified, top, guard).await
                        }
                        None => place(&part_path, &dir, &name, modified).await,
                    };
                    records.remove(&device, &source);
                    let _ = std::fs::remove_file(&part_path);
                    if let Ok(path) = &placed {
                        tracing::info!("File received: {} ({size} bytes)", path.display());
                        on_saved(path);
                        placing.placed.send_replace(Some(path.clone()));
                    }
                    transfer::finish(&mut stream, placed.is_ok(), Pace::DEFAULT).await;
                    // The sender stopped waiting before this: its retry is
                    // still to come.
                    if placed.is_ok() && began.elapsed() >= Pace::DEFAULT.slow_step(size) {
                        tokio::spawn(async move {
                            tokio::time::sleep(PLACED_LATE_KEPT).await;
                            drop(placing);
                        });
                    }
                    placed
                }
            });
            completion.await.map_err(|e| io_error("place", e))?
        }
        Err(e) => {
            // Only a broken connection is worth continuing; a changed or
            // damaged file, or a refused size, starts over next time.
            if !(resumable && matches!(e, TransferError::Io(_))) {
                forget();
            }
            Err(io_error("receive", e))
        }
    }
}

/// Receive a file another of the owner's computers offered this one (2h),
/// on the stream it opened on this computer's link to it, as a phone's
/// share is received: into Downloads (a folder send's file under its own
/// new folder), continuing what an earlier attempt left, and announced.
/// `offer` is the offer's body (`name`, `size`, `source`, and a folder
/// send's `folderId`, `folder`, `path`).
pub(crate) async fn receive_offered(
    stream: Box<dyn TransferIo>,
    from: &str,
    offer: &serde_json::Value,
) -> Result<PathBuf> {
    let name = safe_file_name(offer.get("name").and_then(|v| v.as_str()).unwrap_or(""));
    let size = offer.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
    let source = offer
        .get("source")
        .and_then(|v| v.as_str())
        .filter(|s| pocketdesk_core::protocol::partials::valid_source(s))
        .map(str::to_string);
    let dir = download_dir().ok_or_else(|| io_error("receive", "no downloads or home folder"))?;
    let store =
        partials().ok_or_else(|| io_error("receive", "no state folder for the transfer"))?;
    let folder = folder_of(offer);
    let folder_id = folder.as_ref().map(|(id, _, _)| id.clone());
    let (dir, name, top) = match folder {
        None => (dir, name, None),
        Some((folder_id, folder, path)) => {
            let (dir, name) = folder_tops()
                .place(&dir, from, &folder_id, &folder, &path)
                .map_err(|reason| io_error("receive", reason))?;
            let top = folder_tops().top(from, &folder_id);
            (dir, name, top)
        }
    };
    let announced = from.to_string();
    receive_file(
        Route::arrived(stream),
        "",
        Incoming {
            dir: &dir,
            name: &name,
            size,
            device: from,
            source: source.as_deref(),
            store: &store,
            limits: partial_limits(),
            progress: keeping_folder(from, folder_id, |_| {}),
            on_saved: Box::new(move |path: &Path| {
                on_received(path, size, &announced, top.as_deref())
            }),
            modified: received_date(offer),
            replace: None,
            guard: None,
        },
    )
    .await
}

/// The date a share or offer `body` gives its file (K1), held to now; none
/// with Settings "Keep files' dates" off.
pub(crate) fn received_date(body: &serde_json::Value) -> Option<std::time::SystemTime> {
    received_date_when(
        body,
        crate::events::current_config().keep_file_dates,
        std::time::SystemTime::now(),
    )
}

/// [`received_date`] with the setting given.
fn received_date_when(
    body: &serde_json::Value,
    keep: bool,
    now: std::time::SystemTime,
) -> Option<std::time::SystemTime> {
    keep.then(|| pocketdesk_core::protocol::file_time::from_body(body, now))
        .flatten()
}

/// Date the file at `path` `at` (K1). A file that will not take it is kept
/// as it is, and the failure logged.
fn set_date(path: &Path, at: std::time::SystemTime) {
    // Only the right to change its times (K1 review): a file that has gone
    // read-only, or that another program holds, still takes its date.
    let mut options = std::fs::OpenOptions::new();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_WRITE_ATTRIBUTES: u32 = 0x0100;
        options.access_mode(FILE_WRITE_ATTRIBUTES);
    }
    #[cfg(not(windows))]
    options.read(true);
    let set = options.open(path).and_then(|file| file.set_modified(at));
    if let Err(e) = set {
        tracing::warn!("Could not date {}: {e}", path.display());
    }
}

/// Move the finished `part` into `dir` under a name like `name` that no
/// file has yet, and return where it went. A rename when the state folder
/// and `dir` share a volume, else a copy. With `modified`, the file is
/// dated so once it is there (K1).
pub(crate) async fn place(
    part: &Path,
    dir: &Path,
    name: &str,
    modified: Option<std::time::SystemTime>,
) -> Result<PathBuf> {
    tokio::fs::create_dir_all(dir)
        .await
        .map_err(|e| io_error("create_dir", e))?;
    let (final_path, placeholder) = create_unique(dir, name).await?;
    drop(placeholder);
    let moved = match tokio::fs::rename(part, &final_path).await {
        Ok(()) => Ok(()),
        Err(_) => tokio::fs::copy(part, &final_path)
            .await
            .map(|_| ())
            .map_err(|e| io_error("copy", e)),
    };
    if let Err(e) = moved {
        let _ = tokio::fs::remove_file(&final_path).await;
        return Err(e);
    }
    mark_of_the_web(&final_path);
    // After the mark: writing it may touch the file's time.
    if let Some(at) = modified {
        set_date(&final_path, at);
    }
    Ok(final_path)
}

/// Move the finished `part` to `dir/name`, replacing the file of that name
/// (a kept folder is a mirror, not a pile of copies), and return where it
/// went. A rename replaces on both Linux and Windows; across volumes the
/// bytes are copied beside the file first and renamed over it, so the old
/// copy is never left half written. A folder at the place is refused, and so
/// is a folder that no longer lies inside `top` (the kept folder): its real
/// path is read again right before the move, since a link could have been
/// put in the way since the file was accepted, and the folder is not made
/// again here, so nothing is made through one. With a `guard`, what it may
/// replace is put aside right before, once the bytes are beside it.
pub(crate) async fn place_replacing(
    part: &Path,
    dir: &Path,
    name: &str,
    modified: Option<std::time::SystemTime>,
    top: &Path,
    guard: Option<crate::kept_folders::Guard>,
) -> Result<PathBuf> {
    let real_dir = tokio::fs::canonicalize(dir)
        .await
        .map_err(|e| io_error("place", format!("the file's folder is not there: {e}")))?;
    let real_top = tokio::fs::canonicalize(top)
        .await
        .map_err(|e| io_error("place", format!("the kept folder is not there: {e}")))?;
    if !real_dir.starts_with(&real_top) {
        return Err(io_error(
            "place",
            "the file's folder leads out of the kept folder",
        ));
    }
    let final_path = real_dir.join(name);
    if tokio::fs::symlink_metadata(&final_path)
        .await
        .is_ok_and(|m| !m.is_file())
    {
        return Err(io_error(
            "place",
            "a folder or a link is where the file goes",
        ));
    }
    if let Some(guard) = guard {
        // Beside its place first, however long a copy takes: hidden, so no
        // listing names it.
        let beside = real_dir.join(format!(".pd-{}.part", uuid::Uuid::new_v4().simple()));
        let mut came = tokio::fs::rename(part, &beside).await;
        if came.is_err() {
            came = tokio::fs::copy(part, &beside).await.map(|_| ());
        }
        let placed = match came {
            Ok(()) => {
                let (from, to) = (beside.clone(), final_path.clone());
                tokio::task::spawn_blocking(move || guard.put(&from, &to))
                    .await
                    .unwrap_or_else(|e| Err(e.to_string()))
            }
            Err(e) => Err(e.to_string()),
        };
        if let Err(e) = placed {
            let _ = tokio::fs::remove_file(&beside).await;
            return Err(io_error("place", e));
        }
    } else if tokio::fs::rename(part, &final_path).await.is_err() {
        // Another volume: a name of its own beside the file, short whatever
        // the file's name is.
        let beside = dir.join(format!(".pd-{}.part", uuid::Uuid::new_v4().simple()));
        let copied = tokio::fs::copy(part, &beside)
            .await
            .map_err(|e| io_error("copy", e));
        let moved = match copied {
            Ok(_) => tokio::fs::rename(&beside, &final_path)
                .await
                .map_err(|e| io_error("replace", e)),
            Err(e) => Err(e),
        };
        if let Err(e) = moved {
            let _ = tokio::fs::remove_file(&beside).await;
            return Err(e);
        }
    }
    mark_of_the_web(&final_path);
    if let Some(at) = modified {
        set_date(&final_path, at);
    }
    // Written through the real path (checked above), but named as the
    // caller knows it: on Windows the real one has the verbatim prefix
    // and the long user name, which the owner would see in messages.
    Ok(dir.join(name))
}

/// Connect to the phone at `from`, receive `size` bytes (at most `max`)
/// into memory, and hand them to `keep`. The phone hears "saved" only when
/// `keep` succeeds, so its status byte means the bytes were used, not only
/// received (the clipboard image, roadmap N4). Small and replaced by the
/// next copy, so it never resumes; the whole-file hash is still checked.
pub(crate) async fn receive_bytes<F, Fut>(
    route: Route,
    key: &str,
    size: u64,
    max: u64,
    keep: F,
) -> Result<()>
where
    F: FnOnce(Vec<u8>) -> Fut,
    Fut: std::future::Future<Output = Result<()>>,
{
    receive_bytes_while(route, key, size, max, false, keep).await
}

/// [`receive_bytes`]; with `wanted`, `keep` is dropped when the phone goes
/// away before it is done, as one does that cancelled what it sent.
pub(crate) async fn receive_bytes_while<F, Fut>(
    route: Route,
    key: &str,
    size: u64,
    max: u64,
    wanted: bool,
    keep: F,
) -> Result<()>
where
    F: FnOnce(Vec<u8>) -> Fut,
    Fut: std::future::Future<Output = Result<()>>,
{
    if size == 0 || size > max {
        return Err(io_error(
            "receive",
            format!("refused a declared size of {size}"),
        ));
    }
    let mut stream = route.open().await?;
    // Not on a stream another computer opened (BK3): it presented the key.
    if route.presents_key() {
        present_key(&mut stream, key).await?;
    }
    let mut memory = transfer::Memory::holding(&[]);
    let received = transfer::receive(
        &mut stream,
        &mut memory,
        None,
        Some(size),
        max,
        Pace::DEFAULT,
        |_, _| {},
    )
    .await;
    if let Err(e) = received {
        return Err(io_error("receive", e));
    }
    // The phone has nothing more to say: what it reads is its going away.
    let mut more = [0u8; 1];
    let kept = tokio::select! {
        kept = keep(memory.into_bytes()) => kept,
        _ = tokio::io::AsyncReadExt::read(&mut stream, &mut more), if wanted => {
            return Err(io_error("receive", "the phone stopped it"));
        }
    };
    transfer::finish(&mut stream, kept.is_ok(), Pace::DEFAULT).await;
    kept
}

pub(crate) fn io_error(operation: &'static str, detail: impl std::fmt::Display) -> PocketdeskError {
    PocketdeskError::Io {
        operation,
        detail: detail.to_string(),
    }
}

#[cfg(test)]
mod tests {
    /// O7 review: each ask is one file from that phone, for ten minutes.
    #[test]
    fn a_file_asked_for_is_told_apart_from_one_sent_unasked() {
        let t0 = std::time::Instant::now();
        let mut asked = Asked::default();
        assert!(!asked.take("phone", t0), "nothing asked");
        asked.note("phone", t0);
        asked.note("phone", t0);
        assert!(!asked.take("other", t0), "another phone");
        assert!(asked.take("phone", t0));
        assert!(asked.take("phone", t0));
        assert!(!asked.take("phone", t0), "two asks, two files");
        asked.note("phone", t0);
        assert!(
            !asked.take("phone", t0 + Duration::from_secs(601)),
            "ten minutes on"
        );
    }

    use super::*;

    /// K1 review: with "Keep files' dates" off, a body's date is no date.
    #[test]
    fn a_date_is_none_with_the_setting_off() {
        let body = serde_json::json!({ "lastModified": 1_780_000_000_000u64 });
        let now = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_800_000_000);
        let june = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_780_000_000);
        assert_eq!(received_date_when(&body, true, now), Some(june));
        assert_eq!(received_date_when(&body, false, now), None);
    }

    /// K1 review: a read-only file takes its date too.
    #[test]
    fn a_read_only_file_takes_its_date() {
        let dir = std::env::temp_dir().join(format!("pd-k1-readonly-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.txt");
        std::fs::write(&file, b"hello").unwrap();
        let mut permissions = std::fs::metadata(&file).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&file, permissions.clone()).unwrap();
        let june = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_780_000_000);
        set_date(&file, june);
        assert_eq!(std::fs::metadata(&file).unwrap().modified().unwrap(), june);
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        std::fs::set_permissions(&file, permissions).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// K1: a placed file takes the date it is given, and keeps its own
    /// without one.
    #[tokio::test]
    async fn a_placed_file_takes_its_date() {
        let dir = std::env::temp_dir().join(format!("pd-k1-place-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let june = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_780_000_000);
        let part = dir.join("a.part");
        std::fs::write(&part, b"hello").unwrap();
        let dated = place(&part, &dir, "a.txt", Some(june)).await.unwrap();
        assert_eq!(std::fs::metadata(&dated).unwrap().modified().unwrap(), june);
        let part = dir.join("b.part");
        std::fs::write(&part, b"hello").unwrap();
        let undated = place(&part, &dir, "b.txt", None).await.unwrap();
        let age = std::time::SystemTime::now()
            .duration_since(std::fs::metadata(&undated).unwrap().modified().unwrap())
            .unwrap_or_default();
        assert!(age.as_secs() < 60, "its own date: now");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A kept folder is a mirror: the file replaces its older copy, takes
    /// its date, and never lands on a folder.
    #[tokio::test]
    async fn a_kept_file_replaces_its_older_copy_and_never_a_folder() {
        let dir = std::env::temp_dir().join(format!("pd-kept-replace-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("in")).unwrap();
        let june = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_780_000_000);
        std::fs::write(dir.join("in").join("a.txt"), b"old").unwrap();
        let part = dir.join("a.part");
        std::fs::write(&part, b"newer bytes").unwrap();
        let placed = place_replacing(&part, &dir.join("in"), "a.txt", Some(june), &dir, None)
            .await
            .unwrap();
        assert_eq!(
            placed,
            dir.join("in").join("a.txt"),
            "the same name, no (1)"
        );
        assert_eq!(std::fs::read(&placed).unwrap(), b"newer bytes");
        assert_eq!(
            std::fs::metadata(&placed).unwrap().modified().unwrap(),
            june
        );
        assert!(!part.exists(), "the part was moved");
        // The ordinary place keeps both.
        let part = dir.join("b.part");
        std::fs::write(&part, b"third").unwrap();
        let other = place(&part, &dir.join("in"), "a.txt", None).await.unwrap();
        assert_eq!(other, dir.join("in").join("a (1).txt"));
        // A folder where the file goes is refused, and the part is left.
        std::fs::create_dir_all(dir.join("in").join("d")).unwrap();
        let part = dir.join("c.part");
        std::fs::write(&part, b"x").unwrap();
        assert!(
            place_replacing(&part, &dir.join("in"), "d", None, &dir, None)
                .await
                .is_err()
        );
        assert!(dir.join("in").join("d").is_dir());
        // A folder that stopped being inside the kept folder since the file
        // was accepted (a link put there meanwhile) gets nothing, and none is
        // made through it.
        #[cfg(unix)]
        {
            let outside = temp_dir("kept-replace-out");
            std::os::unix::fs::symlink(&outside, dir.join("in").join("swapped")).unwrap();
            let part = dir.join("d.part");
            std::fs::write(&part, b"escape").unwrap();
            let err = place_replacing(
                &part,
                &dir.join("in").join("swapped"),
                "x.bin",
                None,
                &dir.join("in"),
                None,
            )
            .await;
            assert!(err.is_err());
            assert!(!outside.join("x.bin").exists());
            // A folder that is gone is not made again here.
            let gone = dir.join("in").join("gone");
            assert!(
                place_replacing(&part, &gone, "x.bin", None, &dir.join("in"), None)
                    .await
                    .is_err()
            );
            assert!(!gone.exists());
            let _ = std::fs::remove_dir_all(&outside);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn received_files_go_to_the_chosen_folder_only_when_it_is_one() {
        let dir = std::env::temp_dir().join(format!("pd-c2-folder-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let none: &[PathBuf] = &[];
        assert_eq!(
            chosen_folder(&dir.display().to_string(), none),
            Some(dir.clone())
        );
        assert_eq!(chosen_folder("", none), None, "unset: Downloads");
        assert_eq!(chosen_folder("   ", none), None);
        assert_eq!(chosen_folder("relative/folder", none), None, "not absolute");
        let gone = dir.join("gone");
        assert_eq!(
            chosen_folder(&gone.display().to_string(), none),
            None,
            "gone"
        );
        let file = dir.join("a-file");
        std::fs::write(&file, b"x").unwrap();
        assert_eq!(
            chosen_folder(&file.display().to_string(), none),
            None,
            "not a folder"
        );
        // The server's own folders, and inside them, are never it.
        let inside = dir.join("inside");
        std::fs::create_dir_all(&inside).unwrap();
        let ours = [dir.clone()];
        assert_eq!(chosen_folder(&dir.display().to_string(), &ours), None);
        assert_eq!(chosen_folder(&inside.display().to_string(), &ours), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
    use tokio::io::AsyncReadExt;
    use tokio::net::TcpListener;

    fn parts(p: &[&str]) -> Vec<String> {
        p.iter().map(|s| s.to_string()).collect()
    }

    const FOLDER_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const FOLDER_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    #[test]
    fn the_files_of_one_folder_share_a_new_top_folder() {
        let downloads = temp_dir("folders");
        let tops = FolderTops::default();
        std::fs::create_dir_all(downloads.join("Photos")).unwrap(); // already there
        let (dir, name) = tops
            .place(
                &downloads,
                "phone",
                FOLDER_A,
                "Photos",
                &parts(&["2026", "beach.jpg"]),
            )
            .unwrap();
        assert_eq!(dir, downloads.join("Photos (1)").join("2026"));
        assert_eq!(name, "beach.jpg");
        assert!(dir.is_dir());
        let (dir, _) = tops
            .place(
                &downloads,
                "phone",
                FOLDER_A,
                "Photos",
                &parts(&["top.jpg"]),
            )
            .unwrap();
        assert_eq!(
            dir,
            downloads.join("Photos (1)"),
            "the same send, the same folder"
        );
        let (dir, _) = tops
            .place(
                &downloads,
                "phone",
                FOLDER_B,
                "Photos",
                &parts(&["top.jpg"]),
            )
            .unwrap();
        assert_eq!(
            dir,
            downloads.join("Photos (2)"),
            "another send, a new folder"
        );
        let (dir, _) = tops
            .place(
                &downloads,
                "other-phone",
                FOLDER_A,
                "Photos",
                &parts(&["x.jpg"]),
            )
            .unwrap();
        assert_eq!(
            dir,
            downloads.join("Photos (3)"),
            "another phone's id is its own"
        );
    }

    #[test]
    fn a_folder_send_that_keeps_going_keeps_its_folder() {
        let downloads = temp_dir("folder-long").join("Downloads");
        let tops = FolderTops::default();
        let start = std::time::Instant::now();
        let at = |minutes: u64| start + Duration::from_secs(minutes * 60);
        let place = |file: &str, now| {
            tops.place_at(
                &downloads,
                "phone",
                FOLDER_A,
                "Photos",
                &parts(&[file]),
                now,
            )
            .unwrap()
            .0
        };
        let first = place("a.jpg", at(0));
        // Files keep coming for longer than the TTL, never far apart.
        assert_eq!(place("b.jpg", at(50)), first);
        assert_eq!(
            place("c.jpg", at(100)),
            first,
            "past an hour from the first"
        );
        // One large file takes longer than the TTL, its bytes arriving.
        tops.touch_at("phone", FOLDER_A, at(155));
        assert_eq!(place("d.jpg", at(210)), first, "110 minutes for one file");
        // Another send's bytes do not keep this one.
        tops.touch_at("phone", "another", at(260));
        // A send idle for longer than the TTL is forgotten.
        assert_ne!(place("e.jpg", at(210 + 61)), first);
    }

    #[test]
    fn a_folder_path_that_climbs_out_is_refused() {
        let downloads = temp_dir("folders-bad");
        let tops = FolderTops::default();
        for bad in [
            parts(&["..", "x"]),
            parts(&["a", "..", "..", "x"]),
            parts(&["C:", "x"]),
            parts(&[]),
        ] {
            assert!(
                tops.place(&downloads, "phone", FOLDER_A, "Photos", &bad)
                    .is_err(),
                "{bad:?}"
            );
        }
        assert!(
            tops.place(&downloads, "phone", "not-an-id", "Photos", &parts(&["x"]))
                .is_err()
        );
        assert!(
            tops.place(&downloads, "phone", FOLDER_A, "..", &parts(&["x"]))
                .is_err()
        );
        assert_eq!(
            std::fs::read_dir(&downloads).unwrap().count(),
            0,
            "nothing was made"
        );
    }

    #[test]
    fn the_sweep_leaves_a_part_a_receive_is_writing() {
        let store = Store::new(temp_dir("sweep-in-use"));
        let part = store.dir().join("busy.part");
        std::fs::write(&part, b"half").unwrap();
        let nothing_kept = pocketdesk_core::protocol::partials::Limits {
            max_age_secs: 0,
            per_device: 0,
            total_bytes: 0,
        };
        let writing = InUse::new("busy.part");
        sweep_partials(&store, nothing_kept);
        assert!(part.exists(), "another transfer's sweep must not take it");
        drop(writing);
        sweep_partials(&store, nothing_kept);
        assert!(!part.exists(), "once unused, an orphan part goes");
    }

    #[tokio::test]
    async fn a_retry_replaces_the_attempt_still_running_for_its_file() {
        static RUNNING: std::sync::OnceLock<Running> = std::sync::OnceLock::new();
        let running = RUNNING.get_or_init(Running::default);
        let slots = std::sync::Arc::new(TransferSlots::new(2, 1));
        // A stale attempt: holds the phone's one slot and never ends.
        let slot = slots.take("phone").unwrap();
        running
            .spawn("file-a".into(), async move {
                let _slot = slot;
                std::future::pending::<()>().await;
            })
            .await;
        assert!(
            slots.take("phone").is_err(),
            "the stale attempt holds the slot"
        );
        running.supersede("file-a").await;
        assert!(!running.is_running("file-a").await);
        let slot = slots.take("phone").expect("the slot came back");
        // A finished attempt forgets itself.
        running
            .spawn("file-b".into(), async move { drop(slot) })
            .await;
        for _ in 0..50 {
            if !running.is_running("file-b").await {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(!running.is_running("file-b").await);
    }

    #[test]
    fn a_phones_next_file_is_not_refused_while_its_last_one_finishes() {
        let slots = TransferSlots::new(MAX_TRANSFERS, MAX_TRANSFERS_PER_PHONE);
        let finishing = slots.take("phone-a").unwrap();
        let next = slots.take("phone-a").expect("the next queued file");
        let other = slots
            .take("phone-b")
            .expect("another phone still gets a slot");
        assert!(slots.take("phone-a").is_err(), "but not a third");
        drop((finishing, next, other));
    }

    #[test]
    fn one_phone_cannot_take_every_transfer_slot() {
        let slots = TransferSlots::new(2, 1);
        let a = slots.take("phone-a").unwrap();
        assert!(
            slots.take("phone-a").is_err(),
            "a phone's second transfer waits"
        );
        let b = slots.take("phone-b").unwrap();
        assert!(slots.take("phone-c").is_err(), "the desktop's limit");
        drop(a);
        assert!(
            slots.take("phone-a").is_ok(),
            "a finished transfer frees both"
        );
        drop(b);
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ll-share-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_desktop_connects_back_only_to_a_real_remote_host() {
        for ok in ["192.168.1.20", "10.0.0.2", "100.64.1.2", "2001:db8::1"] {
            assert!(dialable(ok.parse().unwrap()), "{ok}");
        }
        for no in [
            "127.0.0.1",
            "::1",
            "0.0.0.0",
            "169.254.169.254",
            "fe80::1",
            "224.0.0.1",
            "255.255.255.255",
            "::ffff:127.0.0.1",
        ] {
            assert!(!dialable(no.parse().unwrap()), "{no}");
        }
    }

    #[test]
    fn a_name_from_the_phone_never_names_a_path() {
        for (raw, want) in [
            ("photo.jpg", "photo.jpg"),
            ("../../.bashrc", "bashrc"),
            ("/home/u/.ssh/authorized_keys", "authorized_keys"),
            ("C:\\Windows\\System32\\evil.dll", "evil.dll"),
            ("..\\..\\x.txt", "x.txt"),
            ("a<b>c:d\"e|f?g*h.txt", "abcdefgh.txt"),
            ("CON", "_CON"),
            ("com1.txt", "_com1.txt"),
            ("COM10.txt", "COM10.txt"),
            ("con .txt", "_con .txt"),
            ("COM¹.log", "_COM¹.log"),
            ("CONIN$", "_CONIN$"),
            ("invoice\u{202E}fdp.exe", "invoicefdp.exe"),
            ("a\u{200B}b.txt", "ab.txt"),
            ("trailing. . .", "trailing"),
            ("", "shared_file"),
            ("..", "shared_file"),
            ("\u{0}\u{7}", "shared_file"),
            ("résumé 2026.pdf", "résumé 2026.pdf"),
        ] {
            assert_eq!(safe_file_name(raw), want, "{raw:?}");
        }
        assert_eq!(safe_file_name(&"a".repeat(500)).len(), MAX_NAME_BYTES);
        let long = format!("{}.pdf", "文".repeat(200));
        let fitted = safe_file_name(&long);
        assert!(
            fitted.len() <= MAX_NAME_BYTES && fitted.ends_with(".pdf"),
            "{fitted}"
        );
    }

    #[tokio::test]
    async fn an_existing_file_is_never_overwritten() {
        let dir = temp_dir("unique");
        std::fs::write(dir.join("a.txt"), "keep").unwrap();
        std::fs::write(dir.join("a (1).txt"), "keep too").unwrap();
        let (path, _) = create_unique(&dir, "a.txt").await.unwrap();
        assert_eq!(path, dir.join("a (2).txt"));
        let (path, _) = create_unique(&dir, "noext").await.unwrap();
        assert_eq!(path, dir.join("noext"));
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "keep");
    }

    const KEY: &str = "0123456789abcdef0123456789abcdef";

    use pocketdesk_core::streaming::transport::CertManager;

    /// This desktop, the phone that asks, and another device.
    fn certs() -> &'static (CertManager, CertManager, CertManager) {
        static CERTS: std::sync::OnceLock<(CertManager, CertManager, CertManager)> =
            std::sync::OnceLock::new();
        CERTS.get_or_init(|| {
            (
                CertManager::new().unwrap(),
                CertManager::new().unwrap(),
                CertManager::new().unwrap(),
            )
        })
    }

    /// The desktop's side of a transfer with the phone that asked.
    fn desktop_tls() -> std::sync::Arc<tokio_rustls::rustls::ClientConfig> {
        let (desktop, phone, _) = certs();
        desktop.transfer_client_config(phone.cert_fingerprint())
    }

    /// Accept one connection as `device` (the phone that asked, or another),
    /// expecting this desktop.
    async fn accept_as(
        device: &CertManager,
        listener: &TcpListener,
    ) -> std::io::Result<tokio_rustls::server::TlsStream<tokio::net::TcpStream>> {
        let (desktop, _, _) = certs();
        let (tcp, _) = listener.accept().await?;
        tokio_rustls::TlsAcceptor::from(
            device
                .transfer_server_config(desktop.cert_fingerprint())
                .unwrap(),
        )
        .accept(tcp)
        .await
    }

    /// A phone-side listener that sends the first `holding` bytes of a
    /// `size`-byte file to whoever presents [`KEY`], with the resumable
    /// transfer, then closes. Yields the send's outcome: the offset the
    /// desktop continued from, or why it did not end saved.
    async fn phone_sending_part(
        data: Vec<u8>,
        size: u64,
    ) -> (
        SocketAddr,
        tokio::task::JoinHandle<std::result::Result<u64, TransferError>>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let outcome = tokio::spawn(async move {
            let mut socket = accept_as(&certs().1, &listener).await.unwrap();
            let mut presented = [0u8; 33];
            socket.read_exact(&mut presented).await.unwrap();
            assert_eq!(&presented, format!("{KEY}\n").as_bytes());
            let mut reader: &[u8] = &data;
            let sent = transfer::send(&mut reader, size, &mut socket, Pace::DEFAULT, |_| {}).await;
            if sent.is_err() {
                // Cut off as a phone's app is, but closed in order: dropped
                // with the desktop's answers unread, Windows resets the
                // connection and can lose bytes still in flight, so the
                // desktop kept fewer than were sent (a flake on Windows CI).
                let _ = socket.shutdown().await;
                let mut rest = Vec::new();
                let _ = socket.read_to_end(&mut rest).await;
            }
            sent
        });
        (addr, outcome)
    }

    /// [`phone_sending_part`] with the whole file.
    async fn phone_sending(
        data: Vec<u8>,
    ) -> (
        SocketAddr,
        tokio::task::JoinHandle<std::result::Result<u64, TransferError>>,
    ) {
        let size = data.len() as u64;
        phone_sending_part(data, size).await
    }

    const SOURCE: &str = "00112233445566778899aabbccddeeff";

    const LIMITS: pocketdesk_core::protocol::partials::Limits =
        pocketdesk_core::protocol::partials::Limits {
            max_age_secs: 3600,
            per_device: 4,
            total_bytes: 1 << 40,
        };

    fn incoming<'a>(
        dir: &'a Path,
        name: &'a str,
        size: u64,
        source: Option<&'a str>,
        store: &'a Store,
    ) -> Incoming<'a> {
        Incoming {
            dir,
            name,
            size,
            device: "phone",
            source,
            store,
            limits: LIMITS,
            progress: Box::new(|_| {}),
            on_saved: Box::new(|_| {}),
            modified: None,
            replace: None,
            guard: None,
        }
    }

    #[test]
    fn a_received_file_is_listed_for_the_desktop_app() {
        let state = temp_dir("list");
        let path = state.join("photo.jpg");
        let toast = received_in(&state, &path, 2_100_000, "192.0.2.7", None);
        assert!(toast.is_some(), "a plain file is announced");
        let files = pocketdesk_core::local::received::read(&state);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].name, "photo.jpg");
        assert_eq!(files[0].size, 2_100_000);
        assert_eq!(files[0].path, path.display().to_string());
        assert_eq!(human_size(2_100_000), "2.0 MB");
        assert_eq!(human_size(512), "512 B");
    }

    #[test]
    fn a_folders_files_are_one_row_and_one_toast() {
        let state = temp_dir("list-folder");
        let top = state.join("Trip");
        let first = received_in(&state, &top.join("a.jpg"), 10, "phone", Some(&top));
        let second = received_in(
            &state,
            &top.join("day 2").join("b.jpg"),
            5,
            "phone",
            Some(&top),
        );
        let (_, body) = first.expect("the folder's first file is announced");
        assert!(body.contains("Trip"), "{body}");
        assert!(second.is_none(), "its later files are not");
        let files = pocketdesk_core::local::received::read(&state);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].name, "Trip/");
        assert_eq!(files[0].path, top.display().to_string());
        assert_eq!(files[0].size, 15);
    }

    #[test]
    fn a_transfer_key_is_32_hex_digits() {
        assert!(is_transfer_key(KEY));
        assert!(!is_transfer_key(""));
        assert!(!is_transfer_key(&KEY[1..]));
        assert!(!is_transfer_key("0123456789abcdef0123456789abcdeg"));
    }

    #[tokio::test]
    async fn bytes_taken_into_memory_are_saved_only_once_they_are_used() {
        let data = vec![9u8; 70_000];
        let (from, status) = phone_sending(data.clone()).await;
        let got = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = got.clone();
        receive_bytes(
            Route::dial(from, desktop_tls()),
            KEY,
            data.len() as u64,
            1 << 20,
            |b| async move {
                *sink.lock().unwrap() = b;
                Ok(())
            },
        )
        .await
        .unwrap();
        assert!(status.await.unwrap().is_ok(), "told it was saved");
        assert_eq!(*got.lock().unwrap(), data);

        let (from, status) = phone_sending(vec![1, 2, 3]).await;
        let refused = receive_bytes(
            Route::dial(from, desktop_tls()),
            KEY,
            3,
            1 << 20,
            |_| async { Err(io_error("clipboard", "not a PNG")) },
        )
        .await;
        assert!(refused.is_err());
        assert!(
            matches!(status.await.unwrap(), Err(TransferError::NotSaved)),
            "received but not used is not saved"
        );
    }

    #[tokio::test]
    async fn work_on_bytes_the_phone_takes_back_is_dropped() {
        struct Dropped(Option<tokio::sync::oneshot::Sender<()>>);
        impl Drop for Dropped {
            fn drop(&mut self) {
                let _ = self.0.take().unwrap().send(());
            }
        }
        let (from, sending) = phone_sending(vec![1, 2, 3]).await;
        let (began, begun) = tokio::sync::oneshot::channel();
        let (end, ended) = tokio::sync::oneshot::channel();
        let route = Route::dial(from, desktop_tls());
        let receiving = tokio::spawn(async move {
            receive_bytes_while(route, KEY, 3, 10, true, |_| async move {
                let _held = Dropped(Some(end));
                let _ = began.send(());
                std::future::pending().await
            })
            .await
        });
        begun.await.unwrap();
        sending.abort();
        let wait = std::time::Duration::from_secs(10);
        tokio::time::timeout(wait, ended).await.unwrap().unwrap();
        assert!(receiving.await.unwrap().is_err());
    }

    #[tokio::test]
    async fn bytes_over_the_limit_are_refused_before_connecting() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let from = listener.local_addr().unwrap();
        for size in [0, 11] {
            assert!(
                receive_bytes(Route::dial(from, desktop_tls()), KEY, size, 10, |_| async {
                    Ok(())
                })
                .await
                .is_err()
            );
        }
        let accepted =
            tokio::time::timeout(std::time::Duration::from_millis(200), listener.accept()).await;
        assert!(accepted.is_err(), "no connection was made");
    }

    #[tokio::test]
    async fn the_desktop_dials_the_phone_and_saves_exactly_the_declared_bytes() {
        let dir = temp_dir("receive");
        let store = Store::new(temp_dir("receive-partials"));
        let data: Vec<u8> = (0..200_000u32).map(|i| i as u8).collect();
        let (from, status) = phone_sending(data.clone()).await;
        let size = data.len() as u64;
        let path = receive_file(
            Route::dial(from, desktop_tls()),
            KEY,
            incoming(&dir, "big.bin", size, Some(SOURCE), &store),
        )
        .await
        .unwrap();
        assert_eq!(path, dir.join("big.bin"));
        assert_eq!(status.await.unwrap().unwrap(), 0, "told it was saved");
        assert_eq!(std::fs::read(path).unwrap(), data);
        let names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["big.bin"], "nothing else in Downloads");
        assert_eq!(
            std::fs::read_dir(store.dir()).unwrap().count(),
            0,
            "no partial kept"
        );
    }

    #[tokio::test]
    async fn a_broken_share_is_continued_by_the_phones_retry() {
        let dir = temp_dir("resume");
        let store = Store::new(temp_dir("resume-partials"));
        let data: Vec<u8> = (0..300_000u32).map(|i| (i * 13) as u8).collect();
        let size = data.len() as u64;

        // The first attempt stops at 120 000 bytes.
        let (from, first) = phone_sending_part(data[..120_000].to_vec(), size).await;
        let broken = receive_file(
            Route::dial(from, desktop_tls()),
            KEY,
            incoming(&dir, "video.mp4", size, Some(SOURCE), &store),
        )
        .await;
        assert!(broken.is_err());
        assert!(first.await.unwrap().is_err());
        assert_eq!(
            std::fs::read_dir(&dir).unwrap().count(),
            0,
            "no half file in Downloads"
        );
        assert_eq!(store.get("phone", SOURCE).unwrap().committed, 120_000);

        // The retry sends only the rest.
        let (from, second) = phone_sending(data.clone()).await;
        let path = receive_file(
            Route::dial(from, desktop_tls()),
            KEY,
            incoming(&dir, "video.mp4", size, Some(SOURCE), &store),
        )
        .await
        .unwrap();
        assert_eq!(second.await.unwrap().unwrap(), 120_000, "continued");
        assert_eq!(std::fs::read(path).unwrap(), data);
        assert!(store.get("phone", SOURCE).is_none(), "the record is gone");
    }

    /// The phone's wait ran out while a large file was still being copied to
    /// another volume: its retry waits for that copy, and neither sends the
    /// file again nor leaves a second one.
    #[tokio::test]
    async fn a_retry_while_the_file_is_placed_waits_for_it() {
        let dir = temp_dir("placing");
        let store = Store::new(temp_dir("placing-partials"));
        let data: Vec<u8> = (0..300_000u32).map(|i| (i * 17) as u8).collect();
        let size = data.len() as u64;
        let part = store
            .dir()
            .join(format!("{}.part", Store::id("phone", SOURCE)));
        let placing = Placing::begin(&part, &dir, "video.mp4");
        assert!(
            Placing::of(&part, &dir.join("Trip"), "video.mp4").is_none(),
            "sent somewhere else too: its own send"
        );

        let (from, phone) = phone_sending(data.clone()).await;
        let place = async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            assert!(!phone.is_finished(), "waits for the copy");
            let path = dir.join("video.mp4");
            std::fs::write(&path, &data).unwrap();
            placing.placed.send_replace(Some(path));
        };
        let retry = receive_file(
            Route::dial(from, desktop_tls()),
            KEY,
            incoming(&dir, "video.mp4", size, Some(SOURCE), &store),
        );
        let (path, ()) = tokio::join!(retry, place);
        assert_eq!(path.unwrap(), dir.join("video.mp4"));
        assert_eq!(phone.await.unwrap().unwrap(), size, "nothing sent again");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "one file");
        drop(placing);
        assert!(Placing::of(&part, &dir, "video.mp4").is_none());

        // A copy that failed (a full disk) fails the retry too: the next
        // attempt starts over.
        let placing = Placing::begin(&part, &dir, "video.mp4");
        let (from, phone) = phone_sending(data).await;
        let retry = receive_file(
            Route::dial(from, desktop_tls()),
            KEY,
            incoming(&dir, "video.mp4", size, Some(SOURCE), &store),
        );
        let (path, ()) = tokio::join!(retry, async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            drop(placing);
        });
        assert!(path.is_err());
        assert!(phone.await.unwrap().is_err(), "never told it was saved");
    }

    /// A placed file the person edited before the phone's retry came: that
    /// retry fails, and the next one is received beside the edited file.
    #[tokio::test]
    async fn a_retry_of_a_placed_file_edited_since_is_received_beside_it() {
        let dir = temp_dir("placed-edited");
        let store = Store::new(temp_dir("placed-edited-partials"));
        let data = vec![7u8; 100_000];
        let size = data.len() as u64;
        let part = store
            .dir()
            .join(format!("{}.part", Store::id("phone", SOURCE)));
        let placing = Placing::begin(&part, &dir, "notes.txt");
        let path = dir.join("notes.txt");
        let edited = vec![8u8; 100_000];
        std::fs::write(&path, &edited).unwrap();
        placing.placed.send_replace(Some(path.clone()));

        let (from, phone) = phone_sending(data.clone()).await;
        let first = receive_file(
            Route::dial(from, desktop_tls()),
            KEY,
            incoming(&dir, "notes.txt", size, Some(SOURCE), &store),
        )
        .await;
        assert!(first.is_err(), "not the file the phone has");
        assert!(phone.await.unwrap().is_err(), "never told it was saved");

        let (from, phone) = phone_sending(data.clone()).await;
        let second = receive_file(
            Route::dial(from, desktop_tls()),
            KEY,
            incoming(&dir, "notes.txt", size, Some(SOURCE), &store),
        )
        .await
        .unwrap();
        phone.await.unwrap().unwrap();
        assert_ne!(second, path);
        assert_eq!(std::fs::read(second).unwrap(), data);
        assert_eq!(std::fs::read(path).unwrap(), edited, "the edit is kept");
        drop(placing);
    }

    /// A link by the internet road (2c), in memory: each stream the desktop
    /// opens is handed to the phone's side.
    struct FakeLink(tokio::sync::mpsc::UnboundedSender<tokio::io::DuplexStream>);

    #[async_trait::async_trait]
    impl OpenLinkStream for FakeLink {
        async fn open(&self) -> std::io::Result<Box<dyn TransferIo>> {
            let (desktop, phone) = tokio::io::duplex(64 * 1024);
            self.0
                .send(phone)
                .map_err(|_| std::io::Error::other("the phone is gone"))?;
            Ok(Box::new(desktop))
        }
    }

    type PhoneStreams = tokio::sync::mpsc::UnboundedReceiver<tokio::io::DuplexStream>;

    fn fake_link() -> (std::sync::Arc<dyn OpenLinkStream>, PhoneStreams) {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        (std::sync::Arc::new(FakeLink(tx)), rx)
    }

    /// The phone's side of a share on the link: the key, then the first
    /// `data` bytes of a `size`-byte file.
    fn phone_sending_on_link(
        mut streams: PhoneStreams,
        data: Vec<u8>,
        size: u64,
    ) -> tokio::task::JoinHandle<(PhoneStreams, std::result::Result<u64, TransferError>)> {
        tokio::spawn(async move {
            let mut stream = streams.recv().await.unwrap();
            let mut presented = [0u8; 33];
            stream.read_exact(&mut presented).await.unwrap();
            assert_eq!(&presented, format!("{KEY}\n").as_bytes());
            let mut reader: &[u8] = &data;
            let sent = transfer::send(&mut reader, size, &mut stream, Pace::DEFAULT, |_| {}).await;
            (streams, sent)
        })
    }

    #[tokio::test]
    async fn a_share_on_the_link_is_saved_and_a_broken_one_continued() {
        let dir = temp_dir("link-share");
        let store = Store::new(temp_dir("link-share-partials"));
        let data: Vec<u8> = (0..300_000u32).map(|i| (i * 11) as u8).collect();
        let size = data.len() as u64;
        let (link, streams) = fake_link();

        // The first attempt stops at 100 000 bytes.
        let first = phone_sending_on_link(streams, data[..100_000].to_vec(), size);
        let broken = receive_file(
            Route::Link(link.clone()),
            KEY,
            incoming(&dir, "photo.raw", size, Some(SOURCE), &store),
        )
        .await;
        assert!(broken.is_err());
        let (streams, sent) = first.await.unwrap();
        assert!(sent.is_err());
        assert_eq!(store.get("phone", SOURCE).unwrap().committed, 100_000);

        // The retry, on a new stream of the same link, sends only the rest.
        let second = phone_sending_on_link(streams, data.clone(), size);
        let path = receive_file(
            Route::Link(link),
            KEY,
            incoming(&dir, "photo.raw", size, Some(SOURCE), &store),
        )
        .await
        .unwrap();
        assert_eq!(second.await.unwrap().1.unwrap(), 100_000, "continued");
        assert_eq!(std::fs::read(path).unwrap(), data, "the SHA-256 held");
    }

    #[tokio::test]
    async fn a_download_on_the_link_sends_the_file_and_waits_for_the_save() {
        let dir = temp_dir("link-fetch");
        let data: Vec<u8> = (0..120_000u32).map(|i| (i * 5) as u8).collect();
        let path = dir.join("a.bin");
        std::fs::write(&path, &data).unwrap();
        let (link, mut streams) = fake_link();
        let phone = tokio::spawn(async move {
            let mut stream = streams.recv().await.unwrap();
            let mut presented = [0u8; 33];
            stream.read_exact(&mut presented).await.unwrap();
            assert_eq!(&presented, format!("{KEY}\n").as_bytes());
            let mut memory = transfer::Memory::holding(&[]);
            let received = transfer::receive(
                &mut stream,
                &mut memory,
                None,
                None,
                MAX_FILE_BYTES,
                Pace::DEFAULT,
                |_, _| {},
            )
            .await;
            transfer::finish(&mut stream, received.is_ok(), Pace::DEFAULT).await;
            memory.into_bytes()
        });
        assert_eq!(
            send_file_to(Route::Link(link), KEY, &path).await.unwrap(),
            data.len() as u64
        );
        assert_eq!(phone.await.unwrap(), data);
    }

    #[tokio::test]
    async fn a_clipboard_image_comes_over_the_link_and_its_limit_holds() {
        let png: Vec<u8> = (0..40_000u32).map(|i| (i % 253) as u8).collect();
        let size = png.len() as u64;
        let (link, streams) = fake_link();
        let phone = phone_sending_on_link(streams, png.clone(), size);
        let kept = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        receive_bytes(Route::Link(link.clone()), KEY, size, size, |bytes| {
            let kept = kept.clone();
            async move {
                *kept.lock().unwrap() = bytes;
                Ok(())
            }
        })
        .await
        .unwrap();
        assert_eq!(phone.await.unwrap().1.unwrap(), 0);
        assert_eq!(*kept.lock().unwrap(), png);
        // Over the limit: refused before a stream is opened.
        assert!(
            receive_bytes(Route::Link(link), KEY, size, size - 1, |_| async { Ok(()) })
                .await
                .is_err()
        );
    }

    #[test]
    fn the_road_decides_how_a_request_is_answered() {
        let (link, _streams) = fake_link();
        let internet = pocketdesk_core::protocol::kdeconnect::TcpDeviceSender::new(
            tokio::io::sink(),
            "phone".into(),
        )
        .with_link_streams(Some(link));
        let home = pocketdesk_core::protocol::kdeconnect::TcpDeviceSender::new(
            tokio::io::sink(),
            "phone".into(),
        )
        .with_peer(Some("192.0.2.20:40000".parse().unwrap()));
        assert!(matches!(
            reach_with(&internet, None, true),
            Ok(Reach::Link(_))
        ));
        assert!(
            reach_with(&internet, None, false)
                .err()
                .is_some_and(|e| e.contains("are off")),
            "the switch off says so"
        );
        assert!(
            reach_with(&internet, Some(5000), true).is_err(),
            "nothing dials back by the internet road"
        );
        assert!(matches!(
            reach_with(&home, Some(5000), true),
            Ok(Reach::Dial(_, 5000))
        ));
        assert!(
            reach_with(&home, None, true).is_err(),
            "at home a request names its port"
        );
    }

    /// "Files over the internet" holds the internet road only: a link by
    /// the Bluetooth road reaches the phone with it off.
    #[test]
    fn files_over_bluetooth_are_not_gated_by_files_over_the_internet() {
        let bluetooth = LinkPhone::on(true);
        let internet = LinkPhone::on(false);
        assert!(matches!(
            reach_with(&bluetooth, None, false),
            Ok(Reach::Link(_))
        ));
        assert!(files_reach_with(&bluetooth, false));
        assert!(
            reach_with(&internet, None, false)
                .err()
                .is_some_and(|e| e.contains("are off")),
            "the internet road is still held to it"
        );
        assert!(!files_reach_with(&internet, false));
        assert!(files_reach_with(&internet, true));
        assert!(
            reach_with(&bluetooth, Some(5000), false).is_err(),
            "nothing dials back by the Bluetooth road"
        );
    }

    /// A phone whose last transfer still crosses over Bluetooth is told at
    /// once to try again; the internet road has no such turn.
    #[test]
    fn one_file_at_a_time_over_bluetooth_is_told() {
        let _state = crate::state::use_test_dirs();
        let phone = LinkPhone {
            id: format!("bt-busy-{}", uuid::Uuid::new_v4().simple()),
            link: fake_link().0,
            radio: true,
            sent: Default::default(),
        };
        let held = crate::bluetooth::turn(&phone.id)
            .try_acquire_owned()
            .unwrap();
        let refused = route(Reach::Link(phone.link.clone()), &phone).err();
        assert_eq!(refused.as_deref(), Some(crate::bluetooth::ONE_AT_A_TIME));
        let internet = LinkPhone {
            radio: false,
            ..phone
        };
        assert!(matches!(
            route(Reach::Link(internet.link.clone()), &internet),
            Ok(Route::Link(_))
        ));
        drop(held);
        let phone = LinkPhone {
            radio: true,
            ..internet
        };
        assert!(matches!(
            route(Reach::Link(phone.link.clone()), &phone),
            Ok(Route::Bluetooth(_))
        ));
    }

    /// On the Bluetooth road a transfer is at most 8 MiB; the home and
    /// internet roads take any size.
    #[test]
    fn a_file_over_eight_mebibytes_waits_for_wifi_on_bluetooth_only() {
        use pocketdesk_core::protocol::bluetooth::TRANSFER_MAX;
        let bluetooth = LinkPhone::on(true);
        assert_eq!(fits_the_road(&bluetooth, TRANSFER_MAX), Ok(()));
        assert!(
            fits_the_road(&bluetooth, TRANSFER_MAX + 1)
                .err()
                .is_some_and(|e| e.contains("waits for Wi-Fi"))
        );
        let internet = LinkPhone::on(false);
        let home = Phone::at("192.0.2.7:51000");
        for size in [TRANSFER_MAX + 1, MAX_FILE_BYTES] {
            assert_eq!(fits_the_road(&internet, size), Ok(()));
            assert_eq!(fits_the_road(&home, size), Ok(()));
        }
    }

    /// A share from the phone over Bluetooth that says it is over 8 MiB is
    /// refused, and the phone is told it waits for Wi-Fi.
    #[tokio::test]
    async fn a_big_share_over_bluetooth_is_told_it_waits_for_wifi() {
        use pocketdesk_core::protocol::bluetooth::TRANSFER_MAX;
        let _state = crate::state::use_test_dirs();
        let plugin = SharePlugin::with_download_dir(temp_dir("bt-share"));
        let phone = LinkPhone::on(true);
        let packet = NetworkPacket::new("kdeconnect.share.request")
            .with_body(serde_json::json!({
                "filename": "a.bin",
                "payloadTransferInfo": { "key": KEY },
            }))
            .with_payload_size(TRANSFER_MAX + 1);
        plugin.handle_packet(&packet, &phone).await.unwrap();
        assert_eq!(phone.refusal().as_deref(), Some(WAITS_FOR_WIFI));
    }

    /// A download over Bluetooth of exactly 8 MiB goes; one byte more is
    /// refused with why, and its offer fails. By the internet road the
    /// bigger one goes.
    #[tokio::test]
    async fn a_download_over_bluetooth_is_held_to_eight_mebibytes() {
        use pocketdesk_core::protocol::bluetooth::TRANSFER_MAX;
        let _state = crate::state::use_test_dirs();
        let dir = temp_dir("bt-fetch");
        let fits = dir.join("fits.bin");
        let over = dir.join("over.bin");
        std::fs::File::create(&fits)
            .unwrap()
            .set_len(TRANSFER_MAX)
            .unwrap();
        std::fs::File::create(&over)
            .unwrap()
            .set_len(TRANSFER_MAX + 1)
            .unwrap();
        let now = std::time::Instant::now();
        crate::offers::offer_at("bt-fits", fits, "phone", now);
        crate::offers::offer_at("bt-over", over.clone(), "phone", now);
        crate::offers::offer_at("internet-over", over, "phone", now);
        let ask = |offer: &str| serde_json::json!({ "offer": offer, "key": KEY });

        let bluetooth = LinkPhone::on(true);
        let fetch = plan_fetch(&ask("bt-fits"), &bluetooth).expect("8 MiB goes");
        assert_eq!(fetch.size, TRANSFER_MAX);
        drop(fetch);
        assert_eq!(
            plan_fetch(&ask("bt-over"), &bluetooth).err().as_deref(),
            Some(WAITS_FOR_WIFI)
        );
        let internet = LinkPhone::on(false);
        assert_eq!(
            plan_fetch(&ask("internet-over"), &internet)
                .map(|f| f.size)
                .ok(),
            Some(TRANSFER_MAX + 1),
            "no limit by the internet road"
        );
    }

    #[tokio::test]
    async fn a_partial_is_continued_only_for_its_own_phone_and_only_while_kept() {
        let dir = temp_dir("resume-other");
        let store = Store::new(temp_dir("resume-other-partials"));
        let data: Vec<u8> = (0..200_000u32).map(|i| (i * 3) as u8).collect();
        let size = data.len() as u64;
        let (from, _) = phone_sending_part(data[..90_000].to_vec(), size).await;
        let _ = receive_file(
            Route::dial(from, desktop_tls()),
            KEY,
            incoming(&dir, "a.bin", size, Some(SOURCE), &store),
        )
        .await;
        // Another phone sending a file with the same source id starts over.
        let (from, other) = phone_sending(data.clone()).await;
        let mut theirs = incoming(&dir, "a.bin", size, Some(SOURCE), &store);
        theirs.device = "another-phone";
        receive_file(Route::dial(from, desktop_tls()), KEY, theirs)
            .await
            .unwrap();
        assert_eq!(other.await.unwrap().unwrap(), 0);
        assert!(
            store.get("phone", SOURCE).is_some(),
            "the first phone's stays"
        );

        // With nothing kept, a broken share leaves nothing.
        let none = Store::new(temp_dir("resume-none-partials"));
        let (from, _) = phone_sending_part(data[..90_000].to_vec(), size).await;
        let mut not_kept = incoming(&dir, "b.bin", size, Some(SOURCE), &none);
        not_kept.limits.max_age_secs = 0;
        assert!(
            receive_file(Route::dial(from, desktop_tls()), KEY, not_kept)
                .await
                .is_err()
        );
        assert_eq!(std::fs::read_dir(none.dir()).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn a_short_transfer_without_a_source_id_leaves_no_file() {
        let dir = temp_dir("short");
        let store = Store::new(temp_dir("short-partials"));
        let (from, status) = phone_sending_part(vec![1; 10], 20).await;
        assert!(
            receive_file(
                Route::dial(from, desktop_tls()),
                KEY,
                incoming(&dir, "x.bin", 20, None, &store)
            )
            .await
            .is_err()
        );
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        assert_eq!(std::fs::read_dir(store.dir()).unwrap().count(), 0);
        assert!(status.await.unwrap().is_err(), "not saved");
    }

    #[tokio::test]
    async fn an_undeclared_or_huge_size_is_refused_before_connecting() {
        let dir = temp_dir("size");
        let store = Store::new(temp_dir("size-partials"));
        let unused: SocketAddr = "127.0.0.1:9".parse().unwrap();
        for size in [0, MAX_FILE_BYTES + 1] {
            assert!(
                receive_file(
                    Route::dial(unused, desktop_tls()),
                    KEY,
                    incoming(&dir, "x", size, Some(SOURCE), &store)
                )
                .await
                .is_err()
            );
        }
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    }

    /// A phone-side listener for a download: checks the key, receives the
    /// file with the resumable transfer, and answers saved or not. Yields
    /// what it received.
    async fn phone_fetching(saved: bool) -> (SocketAddr, tokio::task::JoinHandle<Vec<u8>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let got = tokio::spawn(async move {
            let mut socket = accept_as(&certs().1, &listener).await.unwrap();
            let mut presented = [0u8; 33];
            socket.read_exact(&mut presented).await.unwrap();
            assert_eq!(&presented, format!("{KEY}\n").as_bytes());
            let mut memory = transfer::Memory::holding(&[]);
            let received = transfer::receive(
                &mut socket,
                &mut memory,
                None,
                None,
                MAX_FILE_BYTES,
                Pace::DEFAULT,
                |_, _| {},
            )
            .await;
            transfer::finish(&mut socket, saved && received.is_ok(), Pace::DEFAULT).await;
            memory.into_bytes()
        });
        (addr, got)
    }

    #[tokio::test]
    async fn a_download_sends_the_size_then_the_bytes_and_waits_for_the_save() {
        let dir = temp_dir("fetch");
        let data: Vec<u8> = (0..150_000u32).map(|i| (i * 7) as u8).collect();
        let path = dir.join("a.bin");
        std::fs::write(&path, &data).unwrap();
        let (to, got) = phone_fetching(true).await;
        assert_eq!(
            send_file_to(Route::dial(to, desktop_tls()), KEY, &path)
                .await
                .unwrap(),
            data.len() as u64
        );
        assert_eq!(got.await.unwrap(), data);
    }

    #[tokio::test]
    async fn a_download_the_phone_could_not_save_fails() {
        let dir = temp_dir("fetch-fail");
        let path = dir.join("a.bin");
        std::fs::write(&path, b"abc").unwrap();
        let (to, _) = phone_fetching(false).await;
        assert!(
            send_file_to(Route::dial(to, desktop_tls()), KEY, &path)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn a_file_that_shrinks_fails_the_send() {
        let (to, got) = phone_fetching(true).await;
        // Listed at 10 bytes, holding 4 by the time it is read.
        let sent = send_reader(Route::dial(to, desktop_tls()), KEY, &mut &b"abcd"[..], 10).await;
        assert!(sent.is_err(), "{sent:?}");
        assert!(got.await.unwrap().len() <= 4, "nothing past what there was");
    }

    #[tokio::test]
    async fn a_device_other_than_the_phone_that_asked_gets_nothing() {
        let dir = temp_dir("fetch-impostor");
        let path = dir.join("a.bin");
        std::fs::write(&path, b"secret").unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let to = listener.local_addr().unwrap();
        let impostor = tokio::spawn(async move {
            let Ok(mut socket) = accept_as(&certs().2, &listener).await else {
                return Vec::new();
            };
            let mut got = Vec::new();
            let _ = socket.read_to_end(&mut got).await;
            got
        });
        assert!(
            send_file_to(Route::dial(to, desktop_tls()), KEY, &path)
                .await
                .is_err()
        );
        assert!(impostor.await.unwrap().is_empty(), "not a byte of it");
    }

    /// The phone's control connection, as the plugin sees it.
    struct Phone {
        peer: SocketAddr,
        sent: std::sync::Mutex<Vec<NetworkPacket>>,
        keyless: bool,
    }

    impl Phone {
        fn at(peer: &str) -> Self {
            Self {
                peer: peer.parse().unwrap(),
                sent: Default::default(),
                keyless: false,
            }
        }

        /// A phone whose connection proved no key: it can move no files.
        fn keyless(peer: &str) -> Self {
            Self {
                keyless: true,
                ..Self::at(peer)
            }
        }

        fn replies(&self) -> Vec<NetworkPacket> {
            self.sent.lock().unwrap().clone()
        }
    }

    #[async_trait::async_trait]
    impl DeviceSender for Phone {
        fn device_id(&self) -> &str {
            "phone"
        }
        fn connection_id(&self) -> &str {
            "conn"
        }
        fn peer_addr(&self) -> Option<SocketAddr> {
            Some(self.peer)
        }
        fn peer_key(&self) -> Option<pocketdesk_core::streaming::PeerKey> {
            if self.keyless {
                return None;
            }
            Some(pocketdesk_core::streaming::PeerKey::Tls(
                certs().1.cert_fingerprint(),
            ))
        }
        async fn send_packet(&self, packet: &NetworkPacket) -> Result<()> {
            self.sent.lock().unwrap().push(packet.clone());
            Ok(())
        }
    }

    fn fetch(body: serde_json::Value) -> NetworkPacket {
        NetworkPacket::new(FETCH).with_body(body)
    }

    fn refusal(phone: &Phone) -> Option<(String, String)> {
        let replies = phone.replies();
        let packet = replies.iter().find(|p| p.packet_type == FETCH_REFUSED)?;
        Some((
            packet.body["key"].as_str()?.to_string(),
            packet.body["reason"].as_str()?.to_string(),
        ))
    }

    /// A file that exists on this computer outside the home folder.
    fn outside_home() -> &'static str {
        if cfg!(windows) {
            r"C:\Windows\System32\drivers\etc\hosts"
        } else {
            "/etc/hosts"
        }
    }

    fn share(size: u64) -> NetworkPacket {
        NetworkPacket::new("kdeconnect.share.request")
            .with_body(serde_json::json!({
                "filename": "a.bin",
                "payloadTransferInfo": { "port": 40000, "key": KEY },
            }))
            .with_payload_size(size)
    }

    /// A file the owner cancelled while it ran (C1): the phone's retry is
    /// refused with why, once, so it stops; a later attempt is not told it
    /// again.
    #[tokio::test]
    async fn a_download_the_owner_cancelled_is_refused_with_why_once() {
        let _state = crate::state::use_test_dirs();
        crate::transfers::cancelled_for_test("offer:c1-cancelled-offer");
        let asked = || {
            fetch(serde_json::json!({
                "offer": "c1-cancelled-offer", "port": 40000, "key": KEY,
            }))
        };
        let phone = Phone::at("192.0.2.7:51000");
        handle_fetch(&asked(), &phone).await;
        let (key, reason) = refusal(&phone).expect("refused");
        assert_eq!(key, KEY);
        assert_eq!(reason, crate::transfers::CANCELLED_HERE);
        let again = Phone::at("192.0.2.7:51001");
        handle_fetch(&asked(), &again).await;
        let (_, reason) = refusal(&again).expect("refused: the offer is gone");
        assert_ne!(reason, crate::transfers::CANCELLED_HERE, "told once");
    }

    /// A refused share is answered, so the phone stops waiting for a
    /// connection that will never come and can say why.
    #[tokio::test]
    async fn a_refused_share_is_answered_with_its_key() {
        let _state = crate::state::use_test_dirs();
        let plugin = SharePlugin::new();
        let loopback = Phone::at("127.0.0.1:51000");
        plugin.handle_packet(&share(10), &loopback).await.unwrap();
        let (key, reason) = refusal(&loopback).expect("a refusal");
        assert_eq!(key, KEY);
        assert!(!reason.is_empty());

        let phone = Phone::at("192.0.2.7:51000");
        plugin
            .handle_packet(&share(MAX_FILE_BYTES + 1), &phone)
            .await
            .unwrap();
        let (key, reason) = refusal(&phone).expect("a refusal for the size");
        assert_eq!(key, KEY);
        assert!(
            reason.contains("size") || reason.contains("large"),
            "{reason}"
        );
    }

    #[tokio::test]
    async fn a_folder_share_whose_path_climbs_out_is_refused() {
        let _state = crate::state::use_test_dirs();
        let plugin = SharePlugin::new();
        let phone = Phone::at("192.0.2.7:51000");
        let packet = NetworkPacket::new("kdeconnect.share.request")
            .with_body(serde_json::json!({
                "filename": "x.txt",
                "folder": "Photos",
                "folderId": FOLDER_A,
                "path": ["..", "..", "x.txt"],
                "payloadTransferInfo": { "port": 40000, "key": KEY },
            }))
            .with_payload_size(10);
        plugin.handle_packet(&packet, &phone).await.unwrap();
        let (key, reason) = refusal(&phone).expect("a refusal");
        assert_eq!(key, KEY);
        assert!(reason.contains("place in the folder"), "{reason}");
    }

    #[tokio::test]
    async fn a_refused_folder_share_makes_no_folder() {
        let _state = crate::state::use_test_dirs();
        let downloads =
            std::env::temp_dir().join(format!("ll-share-refused-folder-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&downloads);
        std::fs::create_dir_all(&downloads).unwrap();
        let plugin = SharePlugin::with_download_dir(downloads.clone());
        // This phone's connection proved no key, so no transfer can start.
        let phone = Phone::keyless("192.0.2.7:51000");
        let packet = NetworkPacket::new("kdeconnect.share.request")
            .with_body(serde_json::json!({
                "filename": "a.jpg",
                "folder": "Photos",
                "folderId": FOLDER_A,
                "path": ["day 1", "a.jpg"],
                "payloadTransferInfo": { "port": 40000, "key": KEY },
            }))
            .with_payload_size(10);
        plugin.handle_packet(&packet, &phone).await.unwrap();
        assert!(refusal(&phone).is_some());
        let made: Vec<_> = std::fs::read_dir(&downloads).unwrap().flatten().collect();
        assert!(made.is_empty(), "{made:?}");
    }

    #[tokio::test]
    async fn a_folder_is_not_promised_to_a_connection_the_desktop_cannot_dial() {
        let plugin = SharePlugin::new();
        let phone = Phone::at("127.0.0.1:51000");
        // A folder that is not there: whatever the order of the checks, this
        // test never offers a real folder or writes the real sent list.
        let home = dirs::home_dir().unwrap();
        let asked = home.join("pd-test-no-such-folder").display().to_string();
        let packet =
            NetworkPacket::new(FOLDER_FETCH).with_body(serde_json::json!({ "path": asked }));
        plugin.handle_packet(&packet, &phone).await.unwrap();
        let reply = phone.replies().pop().expect("an answer");
        assert_eq!(reply.body["queued"], false);
        assert!(
            reply.body["reason"]
                .as_str()
                .unwrap()
                .contains("connect back"),
            "{}",
            reply.body["reason"]
        );
    }

    /// PC3: a denied file share names the key its refusal goes to; one
    /// without a valid key, or another packet, names none.
    #[test]
    fn a_denied_share_names_its_transfer_key() {
        let share = |body| NetworkPacket::new("kdeconnect.share.request").with_body(body);
        assert_eq!(
            share_key(&share(serde_json::json!({
                "filename": "a.txt",
                "payloadTransferInfo": {"key": KEY},
            }))),
            Some(KEY.to_string())
        );
        assert_eq!(
            share_key(&share(
                serde_json::json!({"payloadTransferInfo": {"key": "short"}})
            )),
            None
        );
        assert_eq!(
            share_key(&share(serde_json::json!({"text": "hello"}))),
            None
        );
        let fetch = NetworkPacket::new(FETCH)
            .with_body(serde_json::json!({"payloadTransferInfo": {"key": KEY}}));
        assert_eq!(share_key(&fetch), None);
    }

    #[tokio::test]
    async fn a_folder_request_the_permissions_deny_is_still_answered() {
        let phone = Phone::at("192.0.2.7:51000");
        let asked = NetworkPacket::new(FOLDER_FETCH).with_body(serde_json::json!({ "path": "x" }));
        answer_denied(&asked, &phone).await;
        let reply = phone
            .replies()
            .pop()
            .expect("an answer, not 30 s of silence");
        assert_eq!(reply.body["path"], "x");
        assert_eq!(reply.body["queued"], false);
        assert!(reply.body["reason"].as_str().unwrap().contains("Files"));
        // Other denied packets stay unanswered, as before.
        let other = NetworkPacket::new(FETCH).with_body(serde_json::json!({ "path": "x" }));
        answer_denied(&other, &phone).await;
        assert_eq!(phone.replies().len(), 1);
    }

    #[tokio::test]
    async fn a_folder_outside_home_is_refused_with_its_path() {
        let _state = crate::state::use_test_dirs();
        let plugin = SharePlugin::new();
        assert!(
            plugin.incoming_capabilities().contains(&FOLDER_FETCH),
            "routed to this plugin"
        );
        let phone = Phone::at("192.0.2.7:51000");
        let asked = std::env::temp_dir().display().to_string();
        let packet =
            NetworkPacket::new(FOLDER_FETCH).with_body(serde_json::json!({ "path": asked }));
        plugin.handle_packet(&packet, &phone).await.unwrap();
        let reply = phone.replies().pop().expect("an answer");
        assert_eq!(reply.packet_type, crate::offers::FOLDER_FETCH_REPLY);
        assert_eq!(reply.body["path"], asked.as_str());
        assert_eq!(reply.body["queued"], false);
        assert!(!reply.body["reason"].as_str().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_download_outside_home_is_refused_with_its_key() {
        let _state = crate::state::use_test_dirs();
        let plugin = SharePlugin::new();
        let phone = Phone::at("192.0.2.7:51000");
        let packet =
            fetch(serde_json::json!({ "path": outside_home(), "port": 40000, "key": KEY }));
        plugin.handle_packet(&packet, &phone).await.unwrap();
        let (key, reason) = refusal(&phone).expect("a refusal");
        assert_eq!(key, KEY);
        assert!(!reason.is_empty());
    }

    #[tokio::test]
    async fn an_offer_made_to_another_phone_is_refused() {
        let _state = crate::state::use_test_dirs();
        let plugin = SharePlugin::new();
        let phone = Phone::at("192.0.2.7:51000");
        let file = temp_dir("offer").join("a.txt");
        std::fs::write(&file, "a").unwrap();
        crate::offers::offer_at("offer-for-x", file, "phone-x", std::time::Instant::now());
        let packet =
            fetch(serde_json::json!({ "offer": "offer-for-x", "port": 40000, "key": KEY }));
        plugin.handle_packet(&packet, &phone).await.unwrap();
        let (_, reason) = refusal(&phone).expect("a refusal");
        assert_eq!(reason, "the file was offered to another phone");
    }

    #[tokio::test]
    async fn the_phone_can_decline_an_offer_it_will_not_fetch() {
        let _state = crate::state::use_test_dirs();
        let plugin = SharePlugin::new();
        let phone = Phone::at("192.0.2.7:51000");
        crate::offers::offer_at(
            "offer-declined",
            temp_dir("decline").join("a.txt"),
            "phone",
            std::time::Instant::now(),
        );
        let packet = NetworkPacket::new(crate::offers::DECLINE)
            .with_body(serde_json::json!({ "id": "offer-declined", "reason": "no space" }));
        plugin.handle_packet(&packet, &phone).await.unwrap();
        assert_eq!(
            crate::offers::redeem("offer-declined", "phone"),
            Err("the offer was used or is unknown"),
            "declining used it up"
        );
    }

    #[tokio::test]
    async fn a_download_without_a_usable_key_gets_no_answer() {
        let plugin = SharePlugin::new();
        let phone = Phone::at("192.0.2.7:51000");
        let packet =
            fetch(serde_json::json!({ "path": outside_home(), "port": 40000, "key": "nope" }));
        plugin.handle_packet(&packet, &phone).await.unwrap();
        assert!(phone.replies().is_empty());
    }

    #[tokio::test]
    async fn a_download_is_never_dialled_back_to_this_machine() {
        let _state = crate::state::use_test_dirs();
        let plugin = SharePlugin::new();
        let phone = Phone::at("127.0.0.1:51000");
        let home = dirs::home_dir().unwrap();
        let packet = fetch(serde_json::json!({
            "path": home.display().to_string(), "port": 40000, "key": KEY,
        }));
        plugin.handle_packet(&packet, &phone).await.unwrap();
        assert_eq!(refusal(&phone).map(|(k, _)| k), Some(KEY.to_string()));
    }

    /// An owner phone on a link by the internet road (by the Bluetooth road
    /// with `radio`), in memory: a stub for the phone's side of kept folders
    /// and of the roads' rules (no real phone, no real network).
    struct LinkPhone {
        id: String,
        link: std::sync::Arc<dyn OpenLinkStream>,
        radio: bool,
        sent: std::sync::Mutex<Vec<NetworkPacket>>,
    }

    impl LinkPhone {
        /// The phone "phone" on a link by the Bluetooth road (`radio`) or
        /// by the internet road.
        fn on(radio: bool) -> Self {
            Self {
                id: "phone".to_string(),
                link: fake_link().0,
                radio,
                sent: Default::default(),
            }
        }

        fn refusal(&self) -> Option<String> {
            let sent = self.sent.lock().unwrap();
            let packet = sent.iter().find(|p| p.packet_type == FETCH_REFUSED)?;
            Some(packet.body["reason"].as_str()?.to_string())
        }
    }

    #[async_trait::async_trait]
    impl DeviceSender for LinkPhone {
        fn device_id(&self) -> &str {
            &self.id
        }
        fn connection_id(&self) -> &str {
            "conn"
        }
        fn peer_key(&self) -> Option<pocketdesk_core::streaming::PeerKey> {
            Some(pocketdesk_core::streaming::PeerKey::Tls(
                certs().1.cert_fingerprint(),
            ))
        }
        fn link_streams(&self) -> Option<std::sync::Arc<dyn OpenLinkStream>> {
            Some(self.link.clone())
        }
        fn nearby_by_radio(&self) -> bool {
            self.radio
        }
        async fn send_packet(&self, packet: &NetworkPacket) -> Result<()> {
            self.sent.lock().unwrap().push(packet.clone());
            Ok(())
        }
    }

    /// Send one file of a kept folder through the real share handler, the
    /// phone's side a stub on the link; the streams back for the next file.
    async fn send_kept(
        plugin: &SharePlugin,
        phone: &LinkPhone,
        streams: PhoneStreams,
        folder: &str,
        path: &[&str],
        data: &[u8],
    ) -> PhoneStreams {
        let size = data.len() as u64;
        let source = uuid::Uuid::new_v4().simple().to_string();
        let packet = NetworkPacket::new("kdeconnect.share.request")
            .with_body(serde_json::json!({
                "filename": path.last().unwrap(),
                "keep": true,
                "folderId": folder,
                "folder": "Notes",
                "path": path,
                "sourceId": source,
                "payloadTransferInfo": { "key": KEY },
            }))
            .with_payload_size(size);
        let sending = phone_sending_on_link(streams, data.to_vec(), size);
        plugin.handle_packet(&packet, phone).await.unwrap();
        let (streams, sent) = tokio::time::timeout(Duration::from_secs(30), sending)
            .await
            .expect("the file went in time")
            .unwrap();
        sent.expect("the transfer");
        streams
    }

    /// The files of a generated test folder: seeded bytes, so both sides
    /// can be recomputed, and names that are made up.
    fn generated(seed: u32) -> Vec<(Vec<&'static str>, Vec<u8>)> {
        let make = |n: u32, len: usize| -> Vec<u8> {
            (0..len as u32)
                .map(|i| (i.wrapping_mul(31).wrapping_add(n.wrapping_mul(seed))) as u8)
                .collect()
        };
        vec![
            (vec!["one.bin"], make(1, 40_000)),
            (vec!["docs", "two.bin"], make(2, 150_000)),
            (vec!["docs", "deep", "three.bin"], make(3, 5)),
            (vec!["four.bin"], make(4, 300_000)),
            (vec![".nomedia-like", "five.bin"], make(5, 1_000)),
        ]
    }

    /// The live check of kept folders, in-process: an owner phone stub sends a
    /// generated folder through the real share handler and the real transfer
    /// (the whole-file SHA-256 on both ends), then changes one file and adds
    /// another, and a stranger and a hostile path are refused. Counts and
    /// hashes only.
    #[tokio::test]
    async fn a_kept_folder_arrives_changes_and_is_counted_end_to_end() {
        use sha2::{Digest, Sha256};
        let state = crate::state::use_test_dirs();
        let root = temp_dir("kept-live-root");
        // The config the server reads: the folders go under this test's own
        // root, never the owner's Documents.
        let config_file = pocketdesk_core::local::paths::config_dir()
            .unwrap()
            .join(pocketdesk_core::local::paths::CONFIG_FILE);
        std::fs::create_dir_all(config_file.parent().unwrap()).unwrap();
        std::fs::write(
            &config_file,
            format!("kept_folders_root = {:?}\n", root.display().to_string()),
        )
        .unwrap();
        let config = crate::events::current_config();
        assert_eq!(config.kept_folders_root, root.display().to_string());

        // The owner's phone, paired as one with its key bound.
        let id = "kept-live-phone";
        pocketdesk_core::protocol::kdeconnect::TrustStore::update(
            crate::state::trust_store_path().unwrap(),
            |s| s.trust_phone(id, true),
        )
        .unwrap();
        let key: String = certs()
            .1
            .cert_fingerprint()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        pocketdesk_core::local::device_keys::bind_first(&state, id, &key).unwrap();

        let folder = "c".repeat(32);
        let plugin = SharePlugin::new();
        let (link, mut streams) = fake_link();
        let phone = LinkPhone {
            id: id.to_string(),
            link,
            radio: false,
            sent: Default::default(),
        };
        let files = generated(7);
        let total: usize = files.iter().map(|(_, d)| d.len()).sum();
        for (path, data) in &files {
            streams = send_kept(&plugin, &phone, streams, &folder, path, data).await;
        }
        // The run's end: the computer counts the folder again.
        let end = |sent: u64| {
            NetworkPacket::new(pocketdesk_core::protocol::kept::KEEP_RUN).with_body(
                serde_json::json!({
                    "folderId": folder, "folder": "Notes", "mirror": false,
                    "done": true, "sent": sent, "failed": 0,
                }),
            )
        };
        plugin.handle_packet(&end(5), &phone).await.unwrap();
        let kept = pocketdesk_core::local::kept_folders::read(&state)
            .into_iter()
            .find(|f| f.device_id == id)
            .expect("the folder is recorded");
        let top = PathBuf::from(&kept.path);
        assert!(top.starts_with(&root), "under the test's root: {top:?}");
        let mut hashes = 0;
        for (path, data) in &files {
            let at = path.iter().fold(top.clone(), |dir, part| dir.join(part));
            let there = std::fs::read(&at).unwrap();
            assert_eq!(
                Sha256::digest(&there),
                Sha256::digest(data),
                "the SHA-256 of {path:?}"
            );
            hashes += 1;
        }
        assert_eq!((kept.files, kept.bytes), (5, total as u64));
        assert_eq!((kept.last_sent, kept.last_failed), (5, 0));
        eprintln!("kept folder: {hashes} of 5 files match by SHA-256, {total} bytes");

        // Change one file and add one: only those two go, the changed one
        // replacing its older copy, no `(1)` beside it.
        let changed: Vec<u8> = (0..60_000u32).map(|i| (i * 7) as u8).collect();
        let added: Vec<u8> = (0..2_000u32).map(|i| (i * 3) as u8).collect();
        streams = send_kept(
            &plugin,
            &phone,
            streams,
            &folder,
            &["docs", "two.bin"],
            &changed,
        )
        .await;
        let _ = send_kept(&plugin, &phone, streams, &folder, &["six.bin"], &added).await;
        plugin.handle_packet(&end(2), &phone).await.unwrap();
        let after = pocketdesk_core::local::kept_folders::read(&state)
            .into_iter()
            .find(|f| f.device_id == id)
            .unwrap();
        assert_eq!(
            Sha256::digest(std::fs::read(top.join("docs").join("two.bin")).unwrap()),
            Sha256::digest(&changed)
        );
        assert!(!top.join("docs").join("two (1).bin").exists());
        assert_eq!(after.files, 6);
        assert_eq!(
            after.bytes,
            (total - files[1].1.len() + changed.len() + added.len()) as u64
        );
        assert_eq!(after.last_sent, 2);

        // With deletions not allowed here, a phone that mirrors them deletes
        // nothing: the file stays and the folder says one was kept.
        let gone = NetworkPacket::new(pocketdesk_core::protocol::kept::KEEP_RUN).with_body(
            serde_json::json!({
                "folderId": folder, "folder": "Notes", "mirror": true,
                "gone": [["six.bin"]],
            }),
        );
        plugin.handle_packet(&gone, &phone).await.unwrap();
        assert!(top.join("six.bin").exists(), "kept: deletions are off here");
        let skipped = pocketdesk_core::local::kept_folders::read(&state)
            .into_iter()
            .find(|f| f.device_id == id)
            .unwrap();
        assert_eq!(skipped.deletes_skipped, 1);

        // A hostile path is refused and makes nothing outside the folder.
        let hostile = NetworkPacket::new("kdeconnect.share.request")
            .with_body(serde_json::json!({
                "filename": "x", "keep": true, "folderId": folder, "folder": "Notes",
                "path": ["..", "..", "escaped.bin"],
                "payloadTransferInfo": { "key": KEY },
            }))
            .with_payload_size(10);
        plugin.handle_packet(&hostile, &phone).await.unwrap();
        let refused = phone.sent.lock().unwrap().iter().any(|p| {
            p.packet_type == FETCH_REFUSED
                && p.body["reason"]
                    .as_str()
                    .is_some_and(|r| r.contains("place in the folder"))
        });
        assert!(refused, "a path that climbs is refused");
        assert!(!root.join("escaped.bin").exists());
        assert!(!root.parent().unwrap().join("escaped.bin").exists());

        // A phone that is not one of the owner's is refused outright.
        let stranger = LinkPhone {
            id: "kept-live-stranger".to_string(),
            link: fake_link().0,
            radio: false,
            sent: Default::default(),
        };
        let ask = NetworkPacket::new("kdeconnect.share.request")
            .with_body(serde_json::json!({
                "filename": "a.bin", "keep": true, "folderId": "d".repeat(32),
                "folder": "Mine", "path": ["a.bin"],
                "payloadTransferInfo": { "key": KEY },
            }))
            .with_payload_size(10);
        plugin.handle_packet(&ask, &stranger).await.unwrap();
        let said = stranger.sent.lock().unwrap().iter().find_map(|p| {
            (p.packet_type == FETCH_REFUSED).then(|| p.body["reason"].as_str().unwrap().to_string())
        });
        assert_eq!(
            said.as_deref(),
            Some(pocketdesk_core::protocol::kept::NOT_OWNER)
        );
        assert!(
            pocketdesk_core::local::kept_folders::read(&state)
                .iter()
                .all(|f| f.device_id != "kept-live-stranger")
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
