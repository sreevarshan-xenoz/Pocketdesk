//! `docs/local-api.md` is the local API's contract: every command that takes
//! `--json` must be described there.

use clap::CommandFactory;
use pocketdesk_server::cli::Cli;

#[test]
fn every_command_with_json_is_in_the_local_api_doc() {
    let doc = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../docs/local-api.md"))
        .expect("docs/local-api.md");
    let missing: Vec<String> = Cli::command()
        .get_subcommands()
        .filter(|sub| sub.get_arguments().any(|arg| arg.get_id() == "json"))
        .map(|sub| sub.get_name().to_string())
        // The whole name, so `list` is not found inside `listen`.
        .filter(|name| {
            ![" ", "`", " --"]
                .iter()
                .any(|end| doc.contains(&format!("`pocketdesk {name}{end}")))
        })
        .collect();
    assert!(
        missing.is_empty(),
        "commands with --json missing from docs/local-api.md: {missing:?}"
    );
}

#[test]
fn every_event_kind_is_in_the_local_api_doc() {
    let doc = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../docs/local-api.md"))
        .expect("docs/local-api.md");
    let missing: Vec<&str> = pocketdesk_core::local::events::KINDS
        .iter()
        .copied()
        .filter(|kind| !doc.contains(&format!("`{kind}`")))
        .collect();
    assert!(
        missing.is_empty(),
        "event kinds missing from docs/local-api.md: {missing:?}"
    );
}

/// The other way round: a kind the doc's table names is offered as a hook
/// and declared to Home Assistant only when [`KINDS`] has it.
///
/// [`KINDS`]: pocketdesk_core::local::events::KINDS
#[test]
fn every_event_the_doc_lists_is_a_kind() {
    let doc = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../docs/local-api.md"))
        .expect("docs/local-api.md");
    let listed: Vec<&str> = doc
        .lines()
        .skip_while(|line| !line.starts_with("| `session_started`"))
        .take_while(|line| line.starts_with('|'))
        .filter_map(|line| line.split('|').nth(1))
        .flat_map(|cell| cell.split(','))
        .map(|kind| kind.trim().trim_matches('`'))
        .collect();
    assert!(listed.len() > 20, "the table was read: {listed:?}");
    let unknown: Vec<&&str> = listed
        .iter()
        .filter(|kind| !pocketdesk_core::local::events::KINDS.contains(*kind))
        .collect();
    assert!(unknown.is_empty(), "not in events::KINDS: {unknown:?}");
}

#[test]
fn every_command_is_in_the_man_page() {
    let man = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../man/pocketdesk.1"))
        .expect("man/pocketdesk.1");
    // The command each entry names: its first word, roff's `\-` as `-`.
    let named: Vec<String> = man
        .lines()
        .filter_map(|line| line.strip_prefix(".B "))
        .filter_map(|line| line.split_whitespace().next())
        .map(|word| word.replace("\\-", "-"))
        .collect();
    let missing: Vec<String> = Cli::command()
        .get_subcommands()
        .filter(|sub| !sub.is_hide_set())
        .map(|sub| sub.get_name().to_string())
        .filter(|name| !named.contains(name))
        .collect();
    assert!(
        missing.is_empty(),
        "commands missing from man/pocketdesk.1: {missing:?}"
    );
}
