//! Printing on Windows: its own reader of PDFs draws each page, and the
//! printer's driver takes the picture through GDI, as from any program.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Graphics::Imaging::BitmapEncoder;
use windows::Storage::Streams::{DataReader, DataWriter, InMemoryRandomAccessStream};
use windows::Win32::Foundation::GetLastError;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateDCW, DEVMODE_FIELD_FLAGS, DEVMODEW, DIB_RGB_COLORS,
    DM_COLLATE, DM_COLOR, DM_COPIES, DM_DUPLEX, DM_FORMNAME, DM_IN_BUFFER, DM_ORIENTATION,
    DM_OUT_BUFFER, DM_PAPERLENGTH, DM_PAPERSIZE, DM_PAPERWIDTH, DMCOLLATE_TRUE, DMCOLOR_COLOR,
    DMCOLOR_MONOCHROME, DMDUP_HORIZONTAL, DMDUP_SIMPLEX, DMDUP_VERTICAL, DMORIENT_LANDSCAPE,
    DMORIENT_PORTRAIT, DMPAPER_A3, DMPAPER_A4, DMPAPER_A5, DMPAPER_A6, DMPAPER_B5, DMPAPER_LEGAL,
    DMPAPER_LETTER, DMPAPER_TABLOID, DeleteDC, GET_DEVICE_CAPS_INDEX, GetDeviceCaps, HALFTONE, HDC,
    LOGPIXELSX, LOGPIXELSY, PHYSICALHEIGHT, PHYSICALOFFSETX, PHYSICALOFFSETY, PHYSICALWIDTH,
    ResetDCW, SRCCOPY, SetStretchBltMode, StretchDIBits,
};
use windows::Win32::Graphics::Printing::{
    ClosePrinter, DocumentPropertiesW, EnumPrintersW, GetDefaultPrinterW, OpenPrinterW,
    PRINTER_ENUM_CONNECTIONS, PRINTER_ENUM_LOCAL, PRINTER_HANDLE, PRINTER_INFO_5W,
};
use windows::Win32::Storage::Xps::{
    AbortDoc, DC_COLLATE, DC_COLORDEVICE, DC_COPIES, DC_DUPLEX, DC_PAPERS, DOCINFOW,
    DeviceCapabilitiesW, EndDoc, EndPage, PRINTER_DEVICE_CAPABILITIES, StartDocW, StartPage,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::core::{HSTRING, PCWSTR, PWSTR};

use pocketdesk_core::protocol::print::MOST_TIME;

use super::{Job, Printer, Sides};

/// How long a driver may take to say what its printer can do: one of a
/// printer on the network may ask it.
const ASKED: Duration = Duration::from_secs(8);

/// How long the printer may take over the first page, and each after it.
const TAKEN: Duration = Duration::from_secs(90);

/// How long one that was stopped has to say how far it came.
const LAST_WORD: Duration = Duration::from_secs(3);

/// How long Windows may take over one page.
const PAGE: Duration = Duration::from_secs(60);

/// Documents drawn at once, the pages after the first with them: each takes
/// memory for a page and itself.
static DRAWING: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);

/// The finest a page is drawn, in dots an inch: an A4 page is then 35 MB.
const FINEST: f64 = 300.0;

/// The papers by Windows' number for each, one that is not here has none.
const PAPERS: &[(u32, &str)] = &[
    (DMPAPER_A4, "a4"),
    (DMPAPER_LETTER, "letter"),
    (DMPAPER_LEGAL, "legal"),
    (DMPAPER_A3, "a3"),
    (DMPAPER_A5, "a5"),
    (DMPAPER_A6, "a6"),
    (DMPAPER_B5, "b5"),
    (DMPAPER_TABLOID, "tabloid"),
];

fn failed(what: &str) -> String {
    // SAFETY: reads this thread's last error, no more.
    let code = unsafe { GetLastError() };
    let why = windows::core::Error::from(code.to_hresult()).message();
    format!("{what}: {}", why.trim())
}

/// The printers; those that ask on the computer's screen where to put a
/// file, or whom to send it, are left out: nobody may be there to answer.
fn names() -> Result<Vec<String>, String> {
    let which = PRINTER_ENUM_LOCAL | PRINTER_ENUM_CONNECTIONS;
    let (mut needed, mut count) = (0, 0);
    // SAFETY: `needed` and `count` outlive the call; it writes nothing else.
    let _ = unsafe { EnumPrintersW(which, PCWSTR::null(), 5, None, &mut needed, &mut count) };
    if needed == 0 {
        return Ok(Vec::new());
    }
    // As u64s, for the structures at its start hold pointers.
    let mut room = vec![0u64; (needed as usize).div_ceil(8)];
    // SAFETY: the same bytes, borrowed for the call alone.
    let bytes =
        unsafe { std::slice::from_raw_parts_mut(room.as_mut_ptr().cast::<u8>(), room.len() * 8) };
    // SAFETY: `bytes` is writable and its length is given with it.
    unsafe {
        EnumPrintersW(
            which,
            PCWSTR::null(),
            5,
            Some(bytes),
            &mut needed,
            &mut count,
        )
        .map_err(|e| format!("Windows did not list its printers: {}", e.message()))?;
    }
    // SAFETY: the call wrote `count` of these at the start of `room`, which
    // is aligned for them and outlives this.
    let all = unsafe {
        std::slice::from_raw_parts(room.as_ptr().cast::<PRINTER_INFO_5W>(), count as usize)
    };
    // SAFETY: each is null, or ends in a zero inside `room`.
    let text = |s: PWSTR| {
        (!s.is_null())
            .then(|| unsafe { s.to_string() }.ok())
            .flatten()
    };
    Ok(all
        .iter()
        .filter(|p| !text(p.pPortName).is_some_and(|port| asks_on_screen(&port)))
        .filter_map(|p| text(p.pPrinterName))
        .collect())
}

/// By the port: a file's, the fax's, the note programs', or a folder's, where
/// a maker of PDFs puts its own.
fn asks_on_screen(port: &str) -> bool {
    const ASK: [&str; 5] = ["PORTPROMPT:", "FILE:", "XPSPORT:", "SHRFAX:", "NUL:"];
    port.split(',').any(|one| {
        let one = one.trim().to_ascii_uppercase();
        ASK.contains(&one.as_str()) || one.ends_with("\\*.PDF")
    })
}

fn default_name() -> Option<String> {
    let mut length = 0;
    // SAFETY: with no buffer it only writes the length.
    let _ = unsafe { GetDefaultPrinterW(None, &mut length) };
    let mut name = vec![0u16; length as usize];
    // SAFETY: `name` has the length given with it.
    let got = !name.is_empty()
        && unsafe { GetDefaultPrinterW(Some(PWSTR(name.as_mut_ptr())), &mut length) }.as_bool();
    got.then(|| {
        String::from_utf16_lossy(&name)
            .trim_end_matches('\0')
            .to_string()
    })
}

/// What the driver of the printer called `name` says of `what`.
fn capability(name: &HSTRING, what: PRINTER_DEVICE_CAPABILITIES) -> i32 {
    // SAFETY: `name` ends in a zero; with no buffer nothing is written.
    unsafe { DeviceCapabilitiesW(name, PCWSTR::null(), what, None, None) }
}

fn papers(name: &HSTRING) -> Vec<&'static str> {
    let Ok(count @ 1..) = usize::try_from(capability(name, DC_PAPERS)) else {
        return Vec::new();
    };
    // Room to spare: the driver is not told how much there is.
    let mut numbers = vec![0u16; count + 64];
    let into = PWSTR(numbers.as_mut_ptr());
    // SAFETY: the driver writes the `count` it just named.
    let got = unsafe { DeviceCapabilitiesW(name, PCWSTR::null(), DC_PAPERS, Some(into), None) };
    numbers.truncate(usize::try_from(got).unwrap_or(0).min(count));
    PAPERS
        .iter()
        .filter(|(number, _)| numbers.iter().any(|n| u32::from(*n) == *number))
        .map(|(_, paper)| *paper)
        .collect()
}

fn printer(id: String, is_default: bool) -> Printer {
    let name = HSTRING::from(&id);
    let mut papers = papers(&name);
    // The one it is set to first.
    if let Ok(setup) = Setup::of(&name) {
        // SAFETY: a printer's structure holds this one of the union.
        let set = unsafe { setup.get().Anonymous1.Anonymous1.dmPaperSize };
        let set = PAPERS.iter().find(|(n, _)| i32::from(set) == *n as i32);
        papers.sort_by_key(|paper| set.is_none_or(|(_, set)| set != paper));
    }
    Printer {
        name: id.clone(),
        is_default,
        // Below nothing: the driver does not say.
        colour: u32::try_from(capability(&name, DC_COLORDEVICE))
            .ok()
            .map(|can| can == 1),
        both_sides: capability(&name, DC_DUPLEX) == 1,
        papers,
        id,
    }
}

/// Held while the drivers are asked: one after another, for not all of them
/// bear two at once, and one that never answers keeps it.
static ASKING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub(super) async fn printers() -> Result<Vec<Printer>, String> {
    let (names, default) = tokio::task::spawn_blocking(|| (names(), default_name()))
        .await
        .map_err(|e| e.to_string())?;
    let mut names = names?;
    names.sort_by_key(|name| default.as_ref() != Some(name));
    names.truncate(super::MOST);
    // One whose driver is not done in time is still there to print on.
    let mut all: Vec<Printer> = names
        .iter()
        .map(|name| Printer {
            id: name.clone(),
            name: name.clone(),
            is_default: default.as_ref() == Some(name),
            ..Printer::default()
        })
        .collect();
    let (tell, mut told) = tokio::sync::mpsc::unbounded_channel();
    let ask = async {
        let asking = ASKING.lock().await;
        tokio::task::spawn_blocking(move || {
            let _asking = asking;
            for (at, name) in names.into_iter().enumerate() {
                let is_default = default.as_ref() == Some(&name);
                if tell.send((at, printer(name, is_default))).is_err() {
                    break;
                }
            }
        });
        while let Some((at, printer)) = told.recv().await {
            all[at] = printer;
        }
    };
    let _ = tokio::time::timeout(ASKED, ask).await;
    Ok(all)
}

/// What the driver is told of a job: its structure, with the driver's own
/// part after it.
struct Setup(Vec<u64>);

impl Setup {
    /// As the printer called `name` is set.
    fn of(name: &HSTRING) -> Result<Self, String> {
        Self::asked(name, |_, _| {})
    }

    /// As it is set, changed by `change`, which is told what can be, and
    /// gone over by the driver.
    fn asked(
        name: &HSTRING,
        change: impl FnOnce(&mut DEVMODEW, DEVMODE_FIELD_FLAGS),
    ) -> Result<Self, String> {
        let mut printer = PRINTER_HANDLE::default();
        // SAFETY: `name` ends in a zero, and `printer` outlives the call.
        unsafe { OpenPrinterW(name, &mut printer, None) }
            .map_err(|e| format!("the printer could not be opened: {}", e.message()))?;
        let _closed = scopeguard(move || {
            // SAFETY: opened above, and used no more.
            let _ = unsafe { ClosePrinter(printer) };
        });
        // SAFETY: with no buffer it says how much one takes.
        let size = unsafe { DocumentPropertiesW(None, printer, name, None, None, 0) };
        let size = usize::try_from(size).unwrap_or(0);
        if size < size_of::<DEVMODEW>() {
            return Err(failed("the printer did not say how it is set"));
        }
        let mut setup = Self(vec![0; size.div_ceil(8)]);
        let into = setup.0.as_mut_ptr().cast::<DEVMODEW>();
        // SAFETY: `into` has the room the driver asked for.
        let got =
            unsafe { DocumentPropertiesW(None, printer, name, Some(into), None, DM_OUT_BUFFER.0) };
        if got < 0 {
            return Err(failed("the printer did not say how it is set"));
        }
        // SAFETY: written by the driver just now, aligned as u64s are.
        let now = unsafe { &mut *into };
        let can = now.dmFields;
        change(now, can);
        let both = DM_IN_BUFFER.0 | DM_OUT_BUFFER.0;
        // SAFETY: as above; Windows lets the two buffers be one.
        let got = unsafe { DocumentPropertiesW(None, printer, name, Some(into), Some(into), both) };
        if got < 0 {
            return Err(failed("the printer did not take how to print"));
        }
        Ok(setup)
    }

    fn get(&self) -> &DEVMODEW {
        // SAFETY: made by `asked` alone, which has the driver write it.
        unsafe { &*self.0.as_ptr().cast() }
    }

    fn lie(&mut self, landscape: bool) {
        // SAFETY: as in `get`, and borrowed for writing.
        let now = unsafe { &mut *self.0.as_mut_ptr().cast::<DEVMODEW>() };
        now.dmFields |= DM_ORIENTATION;
        now.Anonymous1.Anonymous1.dmOrientation = way(landscape);
    }
}

fn way(landscape: bool) -> i16 {
    if landscape {
        DMORIENT_LANDSCAPE as i16
    } else {
        DMORIENT_PORTRAIT as i16
    }
}

fn scopeguard<F: FnMut()>(end: F) -> impl Drop {
    struct Guard<F: FnMut()>(F);
    impl<F: FnMut()> Drop for Guard<F> {
        fn drop(&mut self) {
            (self.0)();
        }
    }
    Guard(end)
}

/// One page as a picture: three or four bytes a dot, blue first, its rows
/// from the bottom up when `upward`.
struct Picture {
    width: i32,
    height: i32,
    upward: bool,
    bits: u16,
    bytes: Vec<u8>,
    /// Where in `bytes` the dots start.
    at: usize,
}

/// The picture in `bytes`, a BMP file as Windows writes one.
fn picture(bytes: Vec<u8>) -> Option<Picture> {
    let four = |at: usize| Some(i32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    let two = |at: usize| Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
    if !bytes.starts_with(b"BM") || four(14)? < 40 {
        return None;
    }
    let (width, rows, bits) = (four(18)?, four(22)?, two(28)?);
    let packed = four(30)?;
    // Plain, or with masks that say what plain does.
    let plain = packed == 0
        || packed == 3
            && bits == 32
            && [four(54)?, four(58)?, four(62)?] == [0xff_0000, 0xff00, 0xff];
    let at = usize::try_from(four(10)?).ok()?;
    let height = rows.checked_abs()?;
    if !plain || !matches!(bits, 24 | 32) || !(1..=20_000).contains(&width) || height == 0 {
        return None;
    }
    let row = (width as usize * usize::from(bits)).div_ceil(32) * 4;
    let end = row.checked_mul(height as usize)?.checked_add(at)?;
    (bytes.len() >= end).then_some(Picture {
        width,
        height,
        upward: rows > 0,
        bits,
        bytes,
        at,
    })
}

/// Pages to print: how large each is, in inches, and its picture.
trait Pages {
    fn count(&self) -> u32;
    fn size(&self, page: u32) -> Result<(f64, f64), String>;
    /// The page, `width` by `height` dots.
    fn draw(&self, page: u32, width: u32, height: u32) -> Result<Picture, String>;
}

/// Wait for one of Windows' answers.
macro_rules! within {
    ($asked:expr) => {{
        let asked = $asked.map_err(said)?;
        let until = Instant::now() + PAGE;
        while asked.Status().map_err(said)? == windows_future::AsyncStatus::Started {
            if Instant::now() >= until {
                let _ = asked.Cancel();
                return Err("Windows took too long over the document".to_string());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        asked.GetResults().map_err(said)?
    }};
}

fn said(e: windows::core::Error) -> String {
    let why = e.message();
    match why.trim() {
        "" => e.code().to_string(),
        why => why.to_string(),
    }
}

/// A PDF, drawn by Windows.
struct Pdf(PdfDocument);

impl Pdf {
    fn open(pdf: &[u8]) -> Result<Self, String> {
        let stream = InMemoryRandomAccessStream::new().map_err(said)?;
        let writer = DataWriter::CreateDataWriter(&stream).map_err(said)?;
        writer.WriteBytes(pdf).map_err(said)?;
        within!(writer.StoreAsync());
        writer.DetachStream().map_err(said)?;
        stream.Seek(0).map_err(said)?;
        Ok(Self(within!(PdfDocument::LoadFromStreamAsync(&stream))))
    }
}

impl Pages for Pdf {
    fn count(&self) -> u32 {
        self.0.PageCount().unwrap_or(0)
    }

    fn size(&self, page: u32) -> Result<(f64, f64), String> {
        let size = self.0.GetPage(page).and_then(|p| p.Size()).map_err(said)?;
        // In Windows' own dots, 96 an inch.
        Ok((f64::from(size.Width) / 96.0, f64::from(size.Height) / 96.0))
    }

    fn draw(&self, page: u32, width: u32, height: u32) -> Result<Picture, String> {
        let page = self.0.GetPage(page).map_err(said)?;
        let how = PdfPageRenderOptions::new().map_err(said)?;
        how.SetDestinationWidth(width).map_err(said)?;
        how.SetDestinationHeight(height).map_err(said)?;
        how.SetIsIgnoringHighContrast(true).map_err(said)?;
        let bmp = BitmapEncoder::BmpEncoderId().map_err(said)?;
        how.SetBitmapEncoderId(bmp).map_err(said)?;
        let stream = InMemoryRandomAccessStream::new().map_err(said)?;
        within!(page.RenderWithOptionsToStreamAsync(&stream, &how));
        let _ = page.Close();
        let size = u32::try_from(stream.Size().map_err(said)?).map_err(|e| e.to_string())?;
        let from = stream.GetInputStreamAt(0).map_err(said)?;
        let reader = DataReader::CreateDataReader(&from).map_err(said)?;
        within!(reader.LoadAsync(size));
        let mut bytes = vec![0; size as usize];
        reader.ReadBytes(&mut bytes).map_err(said)?;
        picture(bytes).ok_or_else(|| "Windows drew the page as nothing known".to_string())
    }
}

/// Where a page goes on the paper, in the printer's dots: as large as it
/// is, or smaller when the paper is, and in the middle. `(left, top, width,
/// height)`, from the corner the printer can reach.
fn placed(
    page: (f64, f64),
    dots: (f64, f64),
    paper: (f64, f64),
    unreachable: (f64, f64),
) -> [i32; 4] {
    let whole = (page.0 * dots.0, page.1 * dots.1);
    let mut scale = (paper.0 / whole.0).min(paper.1 / whole.1).min(1.0);
    // The same paper, but for how each end rounds it.
    if scale > 0.99 {
        scale = 1.0;
    }
    let size = (whole.0 * scale, whole.1 * scale);
    let left = (paper.0 - size.0) / 2.0 - unreachable.0;
    let top = (paper.1 - size.1) / 2.0 - unreachable.1;
    [left, top, size.0, size.1].map(|v| v.round() as i32)
}

/// Print `pages` as `job` says; `taken` hears of each that the printer has,
/// `stop` ends it between two.
fn run(
    job: &Job,
    pages: &impl Pages,
    output: Option<&HSTRING>,
    taken: impl Fn(),
    stop: &AtomicBool,
) -> Result<(), String> {
    let count = pages.count();
    if count == 0 {
        return Err("the document has no pages".to_string());
    }
    let name = HSTRING::from(&job.printer);
    let mut lies = is_wide(pages.size(0)?);
    // A driver that prints one copy at a time, or each page so many times,
    // is given the pages again.
    let whole = count == 1 || capability(&name, DC_COLLATE) == 1;
    let by_driver = job.copies == 1 || whole && capability(&name, DC_COPIES) >= job.copies as i32;
    let mut setup = Setup::asked(&name, |to, can| {
        // SAFETY: a printer's structure holds this one of the union.
        let page = unsafe { &mut to.Anonymous1.Anonymous1 };
        page.dmOrientation = way(lies);
        page.dmCopies = if by_driver { job.copies as i16 } else { 1 };
        to.dmFields |= DM_ORIENTATION | DM_COPIES;
        if can.contains(DM_COLLATE) {
            to.dmCollate = DMCOLLATE_TRUE;
        }
        if let Some((number, _)) = PAPERS.iter().find(|(_, paper)| Some(*paper) == job.paper) {
            page.dmPaperSize = *number as i16;
            // A length, width or name left from before would be used instead.
            to.dmFields &= !(DM_PAPERLENGTH | DM_PAPERWIDTH | DM_FORMNAME);
            to.dmFields |= DM_PAPERSIZE;
        }
        if can.contains(DM_COLOR) {
            to.dmColor = if job.colour {
                DMCOLOR_COLOR
            } else {
                DMCOLOR_MONOCHROME
            };
        }
        if can.contains(DM_DUPLEX) {
            to.dmDuplex = match job.sides {
                Sides::One => DMDUP_SIMPLEX,
                Sides::LongEdge => DMDUP_VERTICAL,
                Sides::ShortEdge => DMDUP_HORIZONTAL,
            };
        }
    })?;
    // SAFETY: each text ends in a zero, and the setup is the driver's own.
    let to = unsafe { CreateDCW(PCWSTR::null(), &name, PCWSTR::null(), Some(setup.get())) };
    if to.is_invalid() {
        return Err(failed("the printer could not be used"));
    }
    let _deleted = scopeguard(move || {
        // SAFETY: made above, and used no more.
        let _ = unsafe { DeleteDC(to) };
    });
    let title = HSTRING::from(&job.title);
    let document = DOCINFOW {
        cbSize: size_of::<DOCINFOW>() as i32,
        lpszDocName: PCWSTR(title.as_ptr()),
        lpszOutput: output.map_or(PCWSTR::null(), |o| PCWSTR(o.as_ptr())),
        ..Default::default()
    };
    let rounds = if by_driver { 1 } else { job.copies };
    for round in 0..rounds {
        // Each a document of its own, so that no copy starts on the back of
        // the one before.
        // SAFETY: the document's texts outlive the call.
        if unsafe { StartDocW(to, &document) } <= 0 {
            return Err(failed("the printer did not take the document"));
        }
        let still = || {
            let ended = stop.load(Ordering::Relaxed);
            (!ended)
                .then_some(())
                .ok_or_else(|| "the printer took too long".to_string())
        };
        let done = (0..count).try_for_each(|page| {
            still()?;
            let size = pages.size(page)?;
            if is_wide(size) != lies {
                lies = !lies;
                setup.lie(lies);
                // SAFETY: between two pages, as it must be.
                if unsafe { ResetDCW(to, setup.get()) }.is_invalid() {
                    return Err(failed("the printer could not turn the page"));
                }
            }
            one(to, pages, page, size)?;
            taken();
            Ok(())
        });
        // Not when the phone does not want it any more.
        let done = done.and_then(|()| still());
        // SAFETY: the document started above ends here, once.
        let ended = unsafe {
            if done.is_err() {
                AbortDoc(to);
                done
            } else if EndDoc(to) <= 0 {
                Err(failed("the printer did not take the document"))
            } else {
                Ok(())
            }
        };
        ended.map_err(|why| match round {
            0 => why,
            _ => format!("only {round} of {rounds} copies were printed: {why}"),
        })?;
    }
    Ok(())
}

fn is_wide((width, height): (f64, f64)) -> bool {
    width > height
}

/// Print `page` of `pages`, which is `size` inches.
fn one(to: HDC, pages: &impl Pages, page: u32, size: (f64, f64)) -> Result<(), String> {
    // SAFETY: `to` is the printer's, alive in `run`.
    let is = |what: GET_DEVICE_CAPS_INDEX| f64::from(unsafe { GetDeviceCaps(Some(to), what) });
    let dots = (is(LOGPIXELSX), is(LOGPIXELSY));
    let paper = (is(PHYSICALWIDTH), is(PHYSICALHEIGHT));
    if !(size.0 > 0.0 && size.1 > 0.0 && dots.0 > 0.0 && dots.1 > 0.0 && paper.0 > 0.0) {
        return Err("the page or the paper has no size".to_string());
    }
    let unreachable = (is(PHYSICALOFFSETX), is(PHYSICALOFFSETY));
    let [left, top, width, height] = placed(size, dots, paper, unreachable);
    let drawn = |length: i32, dots: f64| {
        let length = f64::from(length) * (FINEST / dots).min(1.0);
        length.round().clamp(1.0, 20_000.0) as u32
    };
    let picture = pages.draw(page, drawn(width, dots.0), drawn(height, dots.1))?;
    let about = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: picture.width,
            biHeight: if picture.upward {
                picture.height
            } else {
                -picture.height
            },
            biPlanes: 1,
            biBitCount: picture.bits,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: `picture` was made to hold its rows from `at` on, and both it
    // and `about` outlive the calls.
    unsafe {
        if StartPage(to) <= 0 {
            return Err(failed("the printer did not take a page"));
        }
        SetStretchBltMode(to, HALFTONE);
        let dots = picture.bytes[picture.at..].as_ptr().cast();
        let (w, h) = (picture.width, picture.height);
        let put = StretchDIBits(
            to,
            left,
            top,
            width,
            height,
            0,
            0,
            w,
            h,
            Some(dots),
            &about,
            DIB_RGB_COLORS,
            SRCCOPY,
        );
        if put == 0 {
            return Err(failed("the printer did not take a page"));
        }
        if EndPage(to) <= 0 {
            return Err(failed("the printer did not take a page"));
        }
    }
    Ok(())
}

pub(super) async fn print(job: &Job, pdf: Vec<u8>) -> Result<(), String> {
    let job = job.clone();
    let turn = DRAWING
        .try_acquire()
        .map_err(|_| "the computer is still printing other documents")?;
    let stop = Arc::new(AtomicBool::new(false));
    // A phone that cancels drops this wait.
    let gone = stop.clone();
    let _gone = scopeguard(move || gone.store(true, Ordering::Relaxed));
    tokio::task::spawn_blocking(move || {
        if !names()?.contains(&job.printer) {
            return Err("that printer is not there any more".to_string());
        }
        let (tell, told) = mpsc::channel();
        let stopped = stop.clone();
        // On a thread of its own, for a driver may never come back.
        std::thread::Builder::new()
            .name("printing".into())
            .spawn(move || {
                let _turn = turn;
                // SAFETY: undone below, on this thread.
                let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                let page = tell.clone();
                let done = Pdf::open(&pdf).and_then(|pages| {
                    drop(pdf);
                    let taken = || drop(page.send(None));
                    run(&job, &pages, None, taken, &stopped)
                });
                if let Err(why) = &done {
                    tracing::warn!("A document was not printed whole: {why}");
                }
                let _ = tell.send(Some(done));
                if com.is_ok() {
                    // SAFETY: what used it is dropped.
                    unsafe { CoUninitialize() };
                }
            })
            .map_err(|e| e.to_string())?;
        let whole = Instant::now() + MOST_TIME;
        loop {
            let left = whole.saturating_duration_since(Instant::now());
            match told.recv_timeout(left.min(TAKEN)) {
                Ok(Some(done)) => return done,
                Ok(None) => {}
                Err(_) => break,
            }
        }
        stop.store(true, Ordering::Relaxed);
        // It may be between two pages, and know how many copies there are.
        let until = Instant::now() + LAST_WORD;
        while let Ok(word) = told.recv_timeout(until.saturating_duration_since(Instant::now())) {
            if let Some(done) = word {
                return done;
            }
        }
        Err("the printer did not take the document".to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bmp(width: i32, rows: i32, bits: u16, packed: i32, header: i32) -> Vec<u8> {
        let row = (width as usize * usize::from(bits)).div_ceil(32) * 4;
        let mut file = b"BM".to_vec();
        file.extend([0; 8]);
        file.extend((14 + header).to_le_bytes());
        for value in [header, width, rows] {
            file.extend(value.to_le_bytes());
        }
        file.extend(1u16.to_le_bytes());
        file.extend(bits.to_le_bytes());
        file.extend(packed.to_le_bytes());
        file.resize(54, 0);
        for mask in [0xff_0000u32, 0xff00, 0xff] {
            file.extend(mask.to_le_bytes());
        }
        file.resize(14 + header as usize, 0);
        file.resize(file.len() + row * rows.unsigned_abs() as usize, 0x40);
        file
    }

    #[test]
    fn a_drawn_page_is_read_as_a_picture() {
        let read = picture(bmp(3, 2, 32, 0, 40)).unwrap();
        assert_eq!((read.width, read.height, read.at), (3, 2, 54));
        assert!(read.upward);
        let read = picture(bmp(3, -2, 32, 3, 124)).unwrap();
        assert_eq!((read.height, read.upward, read.at), (2, false, 138));
        assert!(picture(bmp(5, 2, 24, 0, 40)).is_some());
        // Cut short, squeezed, of no size, or no BMP.
        let mut short = bmp(3, 2, 32, 0, 40);
        short.pop();
        for wrong in [
            short,
            bmp(3, 2, 32, 1, 40),
            bmp(3, 2, 8, 0, 40),
            bmp(3, 0, 32, 0, 40),
            bmp(0, 2, 32, 0, 40),
            b"\x89PNG".to_vec(),
        ] {
            assert!(picture(wrong).is_none());
        }
    }

    #[test]
    fn a_page_is_as_large_as_it_is_and_no_larger_than_the_paper() {
        let a4 = (8.27, 11.69);
        let paper = (4960.0, 7016.0);
        // The paper it was made for: whole, from the paper's own corner.
        let [left, top, width, height] = placed(a4, (600.0, 600.0), paper, (100.0, 120.0));
        assert!((left + 100).abs() <= 2 && (top + 120).abs() <= 2);
        assert!((width - 4960).abs() <= 4 && (height - 7016).abs() <= 4);
        // Smaller: its own size, in the middle.
        assert_eq!(
            placed((4.0, 6.0), (600.0, 600.0), paper, (0.0, 0.0)),
            [1280, 1708, 2400, 3600]
        );
        // Larger: brought down, its shape kept.
        let [left, top, width, height] = placed((16.54, 23.38), (600.0, 600.0), paper, (0.0, 0.0));
        assert!(left >= 0 && top >= 0 && width <= 4960 && height <= 7016);
        assert!((f64::from(height) / f64::from(width) - 23.38 / 16.54).abs() < 0.01);
    }

    #[test]
    fn a_printer_that_asks_on_the_screen_is_told_by_its_port() {
        assert!(asks_on_screen("PORTPROMPT:"));
        assert!(asks_on_screen("LPT1:, file:"));
        assert!(asks_on_screen("Documents\\*.pdf") && asks_on_screen("SHRFAX:"));
        assert!(!asks_on_screen("USB001"));
        assert!(!asks_on_screen("C:\\out\\FILE:x"));
    }

    struct Drawn;
    impl Pages for Drawn {
        fn count(&self) -> u32 {
            2
        }
        fn size(&self, page: u32) -> Result<(f64, f64), String> {
            Ok(if page == 0 {
                (8.27, 11.69)
            } else {
                (11.69, 8.27)
            })
        }
        fn draw(&self, _: u32, width: u32, height: u32) -> Result<Picture, String> {
            picture(bmp(width as i32, height as i32, 24, 0, 40)).ok_or("no picture".into())
        }
    }

    /// Against a printer there is, into a file: `POCKETDESK_TEST_PRINTER`
    /// and `POCKETDESK_TEST_OUTPUT` name them. Nothing is printed.
    #[tokio::test]
    #[ignore = "needs a printer driver"]
    async fn pages_go_through_a_driver() {
        let printer = std::env::var("POCKETDESK_TEST_PRINTER").unwrap();
        let output = HSTRING::from(std::env::var("POCKETDESK_TEST_OUTPUT").unwrap());
        let all = printers().await.unwrap();
        println!("{all:?}");
        assert!(all.iter().any(|p| p.id == printer), "{all:?}");
        let said = serde_json::json!({
            "printer": printer, "title": "Test", "copies": 2, "sides": "long", "paper": "a4",
        });
        let job = Job::read(&said).unwrap();
        let taken = std::cell::Cell::new(0);
        let on = AtomicBool::new(false);
        run(
            &job,
            &Drawn,
            Some(&output),
            || taken.set(taken.get() + 1),
            &on,
        )
        .unwrap();
        assert!(taken.get() == 2 || taken.get() == 4, "{}", taken.get());
        on.store(true, Ordering::Relaxed);
        assert!(run(&job, &Drawn, Some(&output), || {}, &on).is_err());
    }
}
