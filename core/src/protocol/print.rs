//! "Print from the phone": a document the phone's own print dialog hands
//! over, as a PDF, for one of the computer's printers.

/// Both ways. Phone → computer: `{request}` for the printers, answered
/// `{request, ok, printers}`, or a document: `{print: Job…, size, key,
/// port?}`, which the computer opens a transfer for as for a clipboard
/// image, and says "saved" to once the printer's queue has it; a refusal
/// names the `key` in the refusal packet of files.
pub const PRINT: &str = "kdeconnect.pocketdesk.print";

/// The largest document taken: it is held in memory.
pub const MAX_DOCUMENT: u64 = 64 << 20;

/// The longest a computer takes to give a document to its printer's queue;
/// the phone waits a little longer for its word.
pub const MOST_TIME: std::time::Duration = std::time::Duration::from_secs(600);

/// The most copies asked for at once.
pub const MAX_COPIES: u32 = 99;

/// The sizes of paper a phone may ask for: the name both ends use, and its
/// width and height in tenths of a millimetre.
pub const PAPERS: &[(&str, u32, u32)] = &[
    ("a4", 2100, 2970),
    ("letter", 2159, 2794),
    ("legal", 2159, 3556),
    ("a3", 2970, 4200),
    ("a5", 1480, 2100),
    ("a6", 1050, 1480),
    ("b5", 1820, 2570),
    ("tabloid", 2794, 4318),
    ("4x6", 1016, 1524),
    ("5x7", 1270, 1778),
];

/// The name of the paper called `name` in [`PAPERS`], if it is there.
pub fn paper(name: &str) -> Option<&'static str> {
    PAPERS
        .iter()
        .map(|(known, _, _)| *known)
        .find(|known| *known == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_paper_is_known_by_its_name_and_upright() {
        assert_eq!(paper("a4"), Some("a4"));
        assert_eq!(paper("a4 -o raw"), None);
        assert!(PAPERS.iter().all(|(_, width, height)| width < height));
    }
}
