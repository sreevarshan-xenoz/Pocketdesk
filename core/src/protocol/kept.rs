//! Phone folders kept on the computer, by themselves: what the phone's
//! packets say, held to the rules by the computer that reads them.
//!
//! A file of a kept folder is an ordinary share (`kdeconnect.share.request`,
//! the transfer path with its resume and SHA-256) with `keep: true` beside
//! the folder fields a folder send already has: `folderId` (the phone's
//! stable id for the kept folder), `folder` (its name on the phone) and
//! `path` (the file's names under it, checked by [`super::relpath`]). A
//! run's end is a [`KEEP_RUN`] packet. Nothing here touches a disk.

use serde_json::Value;

use super::relpath;

/// Phone → computer: a run's deletions and end, `{folderId, folder, mirror,
/// gone, done, sent, failed}`.
pub const KEEP_RUN: &str = "kdeconnect.pocketdesk.keep_run";

/// Phone → computer: what a folder kept the same on both holds here,
/// `{folderId, port, key}` with one of `list: true` (all of it), `hash:
/// [path…]` (these files, their contents read) or `path` (one file's bytes).
/// The answer is sent to the phone's key as a file is; a refusal is the
/// ordinary `file_fetch_refused`.
pub const KEEP_FETCH: &str = "kdeconnect.pocketdesk.keep_fetch";

/// A share's or fetch's refusal says this when folders may not be kept the
/// same on both sides here.
pub const BOTH_OFF: &str = "Keeping folders the same both ways is turned off on this computer";

/// A share's refusal says this when the file here is not the one the phone
/// last knew: it was changed on this computer, and nothing is replaced.
pub const CHANGED: &str = "the file was changed on this computer";

/// The folder, inside a folder kept the same on both, that holds what was
/// replaced or removed; hidden, so neither side takes it for a file of it.
pub const REMOVED_DIR: &str = ".pocketdesk-removed";

/// The SHA-256 of no bytes: a file of nothing.
pub const EMPTY_SHA: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

/// The most deleted paths one [`KEEP_RUN`] names; a phone sends more in
/// more packets.
pub const MAX_GONE: usize = 200;

/// A share's refusal starts with this when the kept folders hold what the
/// computer's cap allows: the phone stops the run on it, and says so.
pub const FULL: &str = "the kept folders on this computer are full";

/// A share's refusal says this when kept folders are off on the computer.
pub const OFF: &str = "Kept folders are turned off on this computer";

/// A share's or run's refusal says this for a phone that is not one of the
/// owner's own.
pub const NOT_OWNER: &str = "Kept folders take only the owner's own phones";

/// Whether `id` is a kept folder's id: 32 hex digits, as the phone makes it.
pub fn valid_folder_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Whether a share's `body` is for a kept folder.
pub fn is_keep(body: &Value) -> bool {
    body.get("keep").and_then(Value::as_bool) == Some(true)
}

/// The kept folder a file belongs to, and where it sits under it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptFile {
    pub folder_id: String,
    pub label: String,
    /// The file's names under the folder, its own last; each one checked.
    pub path: Vec<String>,
    /// For a folder kept the same on both: the SHA-256 of the file the
    /// phone expects to replace here, empty for none. `None` for a folder
    /// that only goes one way, whose file replaces whatever is here.
    pub was: Option<String>,
}

/// A name as the phone shows a folder: whatever it is, one safe name for a
/// folder here. Anything that cannot be a name is `Folder`.
pub fn folder_name(label: &str) -> String {
    let cleaned: String = label
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '/' | '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    // Trailing dots and spaces are dropped by Windows, and two names could
    // become one.
    let mut name: String = cleaned.trim().trim_end_matches(['.', ' ']).to_string();
    while name.len() > 100 {
        name.pop();
    }
    let name = name.trim_end_matches(['.', ' ']).to_string();
    if relpath::component_problem(&name).is_some() {
        "Folder".to_string()
    } else {
        name
    }
}

/// The file a kept-folder share names, or why it is refused. `None` when
/// the share is not for a kept folder at all.
pub fn kept_file(body: &Value) -> Option<Result<KeptFile, String>> {
    if !is_keep(body) {
        return None;
    }
    Some(read_kept_file(body))
}

fn read_kept_file(body: &Value) -> Result<KeptFile, String> {
    let folder_id = body
        .get("folderId")
        .and_then(Value::as_str)
        .filter(|id| valid_folder_id(id))
        .ok_or("no usable kept-folder id")?
        .to_string();
    let label = body
        .get("folder")
        .and_then(Value::as_str)
        .ok_or("no kept-folder name")?
        .to_string();
    let path =
        names(body.get("path")).ok_or("the file's place in the folder is not a list of names")?;
    if let Some(problem) = relpath::path_problem(&path) {
        return Err(format!("the file's place in the folder: {problem}"));
    }
    let was = match body.get("was") {
        None => None,
        Some(was) => Some(
            was.as_str()
                .filter(|w| w.is_empty() || valid_sha(w))
                .ok_or("what the file replaces is not a SHA-256")?
                .to_string(),
        ),
    };
    Ok(KeptFile {
        folder_id,
        label,
        path,
        was,
    })
}

/// Whether `sha` is a SHA-256 as both sides write it: 64 lowercase hex
/// digits.
pub fn valid_sha(sha: &str) -> bool {
    sha.len() == 64
        && sha
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// What a [`KEEP_FETCH`] asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asked {
    /// Every file of the folder, with the contents' SHA-256 where known.
    List,
    /// These files, their contents read if they were not yet.
    Hash(Vec<Vec<String>>),
    /// One file's bytes.
    File(Vec<String>),
}

/// The folder and what a [`KEEP_FETCH`] body asks for, or why it is refused.
pub fn asked_of(body: &Value) -> Result<(String, Asked), String> {
    let folder_id = body
        .get("folderId")
        .and_then(Value::as_str)
        .filter(|id| valid_folder_id(id))
        .ok_or("no usable kept-folder id")?
        .to_string();
    if body.get("list").and_then(Value::as_bool) == Some(true) {
        return Ok((folder_id, Asked::List));
    }
    if let Some(paths) = body.get("hash").and_then(Value::as_array) {
        let paths = paths
            .iter()
            .take(MAX_GONE)
            .filter_map(|p| names(Some(p)))
            .filter(|p| relpath::path_problem(p).is_none())
            .collect();
        return Ok((folder_id, Asked::Hash(paths)));
    }
    let path = names(body.get("path")).ok_or("no file named")?;
    if let Some(problem) = relpath::path_problem(&path) {
        return Err(format!("the file's place in the folder: {problem}"));
    }
    Ok((folder_id, Asked::File(path)))
}

/// A file of a kept folder as it is here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub path: Vec<String>,
    pub size: u64,
    /// When it was last changed, in milliseconds since 1970.
    pub modified_ms: u64,
    /// Its contents' SHA-256, when they were read.
    pub sha: Option<String>,
}

/// What a kept folder holds here, as text: a first line of `pocketdesk-kept`,
/// `1`, and three yes/no digits, then a line a file: its SHA-256 (`-` when not
/// read, `!` for what is left alone), its size, its date and its path. Tabs
/// part the fields; a name that could not be sent holds none.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Listing {
    /// Whether the folder is there at all.
    pub there: bool,
    /// Whether every folder in it was read: only then is a file that is
    /// not named known to be gone.
    pub whole: bool,
    /// Whether this computer lets the phone's deletions be made here.
    pub deletes: bool,
    pub files: Vec<Listed>,
    /// What is there and is nothing to send or to compare (a link, a folder
    /// too deep): the phone leaves it, and all below it, alone.
    pub left: Vec<Vec<String>>,
}

impl Listing {
    pub fn text(&self) -> String {
        let yes = |b: bool| if b { '1' } else { '0' };
        let mut out = format!(
            "pocketdesk-kept\t1\t{}\t{}\t{}\n",
            yes(self.there),
            yes(self.whole),
            yes(self.deletes)
        );
        for file in &self.files {
            out.push_str(&format!(
                "{}\t{}\t{}\t{}\n",
                file.sha.as_deref().unwrap_or("-"),
                file.size,
                file.modified_ms,
                file.path.join("/")
            ));
        }
        for path in &self.left {
            out.push_str(&format!("!\t0\t0\t{}\n", path.join("/")));
        }
        out
    }
}

/// A JSON list of names, or `None` when it is anything else.
fn names(value: Option<&Value>) -> Option<Vec<String>> {
    value?
        .as_array()?
        .iter()
        .map(|v| v.as_str().map(str::to_string))
        .collect()
}

/// A [`KEEP_RUN`] packet's body, read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub folder_id: String,
    pub label: String,
    /// The phone's own "Mirror deletions" switch.
    pub mirror: bool,
    /// Paths the phone deleted, each a list of names under the folder.
    pub gone: Vec<Vec<String>>,
    /// Files of no bytes the phone has now, each a list of names under the
    /// folder: a share cannot carry nothing, so they are told here, and
    /// made (or emptied) there.
    pub empty: Vec<Vec<String>>,
    /// Whether the folder is kept the same on both: nothing is then
    /// replaced or removed here unless it is what the phone last knew
    /// (`gone_was`, `empty_was`), and what is goes to [`REMOVED_DIR`].
    pub both: bool,
    /// The SHA-256 of each file of `gone` and `empty`, as [`KeptFile::was`].
    pub gone_was: Vec<String>,
    pub empty_was: Vec<String>,
    /// The last packet of the run: how many files went and failed.
    pub end: Option<RunEnd>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunEnd {
    pub sent: u64,
    pub failed: u64,
}

/// Read a [`KEEP_RUN`] body. A deleted path that is not safe is dropped
/// from the list, not repaired; the folder's id must be a valid one.
pub fn run_of(body: &Value) -> Result<Run, String> {
    let folder_id = body
        .get("folderId")
        .and_then(Value::as_str)
        .filter(|id| valid_folder_id(id))
        .ok_or("no usable kept-folder id")?
        .to_string();
    let label = body
        .get("folder")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let both = body.get("both").and_then(Value::as_bool) == Some(true);
    // Each path with what it was; a path that is not safe goes with its own.
    let paths = |key: &str, was: &str| -> (Vec<Vec<String>>, Vec<String>) {
        let list = body.get(key).and_then(Value::as_array);
        let shas = body.get(was).and_then(Value::as_array);
        list.map(|list| {
            list.iter()
                .take(MAX_GONE)
                .enumerate()
                .filter_map(|(i, p)| {
                    let path = names(Some(p))?;
                    if relpath::path_problem(&path).is_some() {
                        return None;
                    }
                    let sha = shas
                        .and_then(|s| s.get(i))
                        .and_then(Value::as_str)
                        .filter(|s| s.is_empty() || valid_sha(s));
                    // Both ways, one that does not say what it was is left
                    // alone.
                    if both && sha.is_none() {
                        return None;
                    }
                    Some((path, sha.unwrap_or_default().to_string()))
                })
                .unzip()
        })
        .unwrap_or_default()
    };
    let (gone, gone_was) = paths("gone", "goneWas");
    let (empty, empty_was) = paths("empty", "emptyWas");
    let count = |key: &str| body.get(key).and_then(Value::as_u64).unwrap_or(0);
    let end = (body.get("done").and_then(Value::as_bool) == Some(true)).then(|| RunEnd {
        sent: count("sent"),
        failed: count("failed"),
    });
    Ok(Run {
        folder_id,
        label,
        mirror: body.get("mirror").and_then(Value::as_bool) == Some(true),
        gone,
        empty,
        both,
        gone_was,
        empty_was,
        end,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ID: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn only_a_share_marked_keep_is_a_kept_file() {
        assert!(kept_file(&json!({"folderId": ID, "folder": "x", "path": ["a"]})).is_none());
        assert!(kept_file(&json!({"keep": false, "folderId": ID})).is_none());
        assert!(kept_file(&json!({"keep": "yes", "folderId": ID})).is_none());
        let file = kept_file(
            &json!({"keep": true, "folderId": ID, "folder": "Notes", "path": ["a", "b.txt"]}),
        )
        .unwrap()
        .unwrap();
        assert_eq!(file.path, ["a", "b.txt"]);
        assert_eq!(file.label, "Notes");
    }

    #[test]
    fn a_kept_file_with_a_bad_id_or_path_is_refused_not_repaired() {
        let share = |id: &str, path: Value| {
            kept_file(&json!({"keep": true, "folderId": id, "folder": "N", "path": path})).unwrap()
        };
        assert!(share("short", json!(["a"])).is_err());
        assert!(share(&"g".repeat(32), json!(["a"])).is_err());
        assert!(share(ID, json!([])).is_err());
        assert!(share(ID, json!("a/b")).is_err());
        assert!(share(ID, json!(["a", 7])).is_err());
        assert!(share(ID, json!(["a", ".."])).is_err());
        assert!(share(ID, json!(["/etc", "passwd"])).is_err());
        assert!(share(ID, json!(["a/../../b"])).is_err());
        assert!(share(ID, json!(["COM1"])).is_err());
        assert!(share(ID, json!([r"C:\Windows"])).is_err());
        let long = "a".repeat(300);
        assert!(share(ID, json!([long])).is_err());
        assert!(
            kept_file(&json!({"keep": true, "folderId": ID, "path": ["a"]}))
                .unwrap()
                .is_err(),
            "no folder name"
        );
    }

    #[test]
    fn a_folders_name_becomes_one_safe_name() {
        assert_eq!(folder_name("WhatsApp Media"), "WhatsApp Media");
        assert_eq!(folder_name("a/b\\c"), "a_b_c");
        assert_eq!(folder_name(".."), "Folder");
        assert_eq!(folder_name("..."), "Folder");
        assert_eq!(folder_name(""), "Folder");
        assert_eq!(folder_name("  "), "Folder");
        assert_eq!(folder_name("NUL"), "Folder");
        assert_eq!(folder_name("Notes. "), "Notes");
        assert_eq!(folder_name("a:b"), "a_b");
        assert!(folder_name(&"x".repeat(500)).len() <= 100);
        // Whatever the phone says, the result passes the path rules.
        for raw in ["../x", "C:\\", "/", "\u{0}", "con.txt", "x\u{202E}y", "\n"] {
            assert_eq!(
                relpath::component_problem(&folder_name(raw)),
                None,
                "{raw:?}"
            );
        }
    }

    #[test]
    fn a_run_drops_unsafe_deletions_and_bounds_the_list() {
        let run = run_of(&json!({
            "folderId": ID, "folder": "Notes", "mirror": true,
            "gone": [["a", "b.txt"], ["..", "x"], ["/etc"], "bad", ["ok"]],
        }))
        .unwrap();
        assert!(run.mirror);
        assert_eq!(run.gone, vec![vec!["a", "b.txt"], vec!["ok"]]);
        assert_eq!(run.end, None);
        let many: Vec<Value> = (0..MAX_GONE + 50)
            .map(|n| json!([format!("f{n}")]))
            .collect();
        assert_eq!(
            run_of(&json!({"folderId": ID, "gone": many}))
                .unwrap()
                .gone
                .len(),
            MAX_GONE
        );
    }

    #[test]
    fn a_runs_empty_files_are_held_to_the_same_rules() {
        let run = run_of(&json!({
            "folderId": ID, "empty": [["a", "e.txt"], ["..", "x"], "bad", ["C:"], ["ok"]],
        }))
        .unwrap();
        assert_eq!(run.empty, vec![vec!["a", "e.txt"], vec!["ok"]]);
        assert!(run.gone.is_empty());
    }

    #[test]
    fn a_run_ends_only_when_it_says_done() {
        let body = json!({"folderId": ID, "sent": 3, "failed": 1});
        assert_eq!(run_of(&body).unwrap().end, None);
        let body = json!({"folderId": ID, "done": true, "sent": 3, "failed": 1});
        assert_eq!(
            run_of(&body).unwrap().end,
            Some(RunEnd { sent: 3, failed: 1 })
        );
        assert!(run_of(&json!({"done": true})).is_err(), "no id");
        assert!(
            !run_of(&json!({"folderId": ID, "mirror": "true"}))
                .unwrap()
                .mirror
        );
    }

    #[test]
    fn a_file_kept_both_ways_says_what_it_replaces_or_is_refused() {
        let share = |was: Value| {
            kept_file(
                &json!({"keep": true, "folderId": ID, "folder": "N", "path": ["a"], "was": was}),
            )
            .unwrap()
        };
        assert_eq!(share(json!("")).unwrap().was.as_deref(), Some(""));
        assert_eq!(
            share(json!(EMPTY_SHA)).unwrap().was.as_deref(),
            Some(EMPTY_SHA)
        );
        assert!(share(json!("abc")).is_err());
        assert!(share(json!(EMPTY_SHA.to_uppercase())).is_err());
        assert!(share(json!(null)).is_err(), "never read as one way");
        let one_way = json!({"keep": true, "folderId": ID, "folder": "N", "path": ["a"]});
        assert_eq!(kept_file(&one_way).unwrap().unwrap().was, None);
    }

    #[test]
    fn a_fetch_asks_for_the_list_for_contents_or_for_one_file() {
        let ask = |body: Value| asked_of(&body);
        assert_eq!(
            ask(json!({"folderId": ID, "list": true})).unwrap().1,
            Asked::List
        );
        assert_eq!(
            ask(json!({"folderId": ID, "hash": [["a"], ["..", "b"], ["c", "d"], 7]}))
                .unwrap()
                .1,
            Asked::Hash(vec![
                vec!["a".to_string()],
                vec!["c".to_string(), "d".to_string()]
            ])
        );
        assert_eq!(
            ask(json!({"folderId": ID, "path": ["a", "b"]})).unwrap().1,
            Asked::File(vec!["a".to_string(), "b".to_string()])
        );
        assert!(ask(json!({"folderId": ID, "path": ["..", "b"]})).is_err());
        assert!(ask(json!({"folderId": ID})).is_err());
        assert!(ask(json!({"folderId": "short", "list": true})).is_err());
    }

    #[test]
    fn a_listing_is_a_line_a_file() {
        let listing = Listing {
            there: true,
            whole: true,
            deletes: false,
            files: vec![
                Listed {
                    path: vec!["a b".to_string(), "c.txt".to_string()],
                    size: 3,
                    modified_ms: 5,
                    sha: None,
                },
                Listed {
                    path: vec!["e".to_string()],
                    size: 0,
                    modified_ms: 6,
                    sha: Some(EMPTY_SHA.to_string()),
                },
            ],
            left: vec![vec!["link".to_string()]],
        };
        assert_eq!(
            listing.text(),
            format!(
                "pocketdesk-kept\t1\t1\t1\t0\n-\t3\t5\ta b/c.txt\n{EMPTY_SHA}\t0\t6\te\n!\t0\t0\tlink\n"
            )
        );
    }

    #[test]
    fn a_run_both_ways_drops_what_does_not_say_what_it_was() {
        let run = run_of(&json!({
            "folderId": ID, "both": true, "mirror": true,
            "gone": [["a"], ["..", "x"], ["b"], ["c"]],
            "goneWas": [EMPTY_SHA, EMPTY_SHA, "nonsense"],
            "empty": [["d"]], "emptyWas": [""],
        }))
        .unwrap();
        assert!(run.both);
        assert_eq!(run.gone, vec![vec!["a".to_string()]]);
        assert_eq!(run.gone_was, vec![EMPTY_SHA.to_string()]);
        assert_eq!(run.empty, vec![vec!["d".to_string()]]);
        assert_eq!(run.empty_was, vec![String::new()]);
        let one_way = run_of(&json!({"folderId": ID, "gone": [["a"], ["b"]]})).unwrap();
        assert!(!one_way.both);
        assert_eq!(one_way.gone.len(), 2);
    }
}
