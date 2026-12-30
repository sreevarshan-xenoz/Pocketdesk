//! The clear sheet over a screen that a phone's drawing is painted on, on
//! Windows: a layered window over the whole monitor, above every other,
//! click-through and never activated, as the laser dot's is. There is one
//! only while something is drawn there.

use pocketdesk_core::streaming::drawing::{Area, Canvas, Drawing, Place, Stroke};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, HBITMAP, HDC,
    HGDIOBJ, SelectObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, HWND_TOPMOST, MSG, PM_REMOVE,
    PeekMessageW, RegisterClassW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
    SetWindowPos, ULW_ALPHA, UPDATELAYEREDWINDOWINFO, UpdateLayeredWindowIndirect, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::w;

/// The screens a drawing is on, each with a sheet once it has a stroke.
pub struct Sheets {
    screens: Vec<Place>,
    sheets: Vec<Sheet>,
}

/// Each monitor's place in the desktop, in its pixels.
fn screens() -> Vec<Place> {
    let screens: Vec<_> = crate::windows_desktop::monitors()
        .into_iter()
        .map(|m| (m.x, m.y, m.width.max(0) as u32, m.height.max(0) as u32))
        .filter(|(_, _, width, height)| *width > 0 && *height > 0)
        .collect();
    let Some(layout) = Place::around(screens.iter().copied()) else {
        return Vec::new();
    };
    screens
        .into_iter()
        .map(|screen| Place { layout, screen })
        .collect()
}

impl Sheets {
    /// The screens as they are now, with no sheet yet; `None` where there
    /// is nothing to draw on.
    pub fn open() -> Option<Self> {
        let screens = screens();
        (!screens.is_empty()).then_some(Self {
            screens,
            sheets: Vec::new(),
        })
    }

    /// Show `drawing`, which `changed`. False when a screen would not take
    /// it.
    pub fn show(&mut self, drawing: &Drawing, changed: &[Stroke]) -> bool {
        for place in &self.screens {
            if !changed.iter().any(|s| place.has(s.start)) {
                continue;
            }
            let at = match self.sheets.iter().position(|s| s.canvas.place() == *place) {
                Some(at) => at,
                None => {
                    let Some(sheet) = Sheet::over(*place) else {
                        return false;
                    };
                    self.sheets.push(sheet);
                    self.sheets.len() - 1
                }
            };
            let sheet = &mut self.sheets[at];
            if let Some(area) = sheet.canvas.paint(drawing, changed)
                && !sheet.present(area)
            {
                return false;
            }
        }
        true
    }

    /// Whether the screens are as they were; the windows' messages are read
    /// and they are put above every other again.
    pub fn stand(&mut self) -> bool {
        let mut msg = MSG::default();
        // SAFETY: this thread's own messages, into a local.
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            // SAFETY: the message just read.
            unsafe { DispatchMessageW(&msg) };
        }
        for sheet in &self.sheets {
            let flags = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW;
            // SAFETY: this thread's own window.
            let _ = unsafe { SetWindowPos(sheet.window, Some(HWND_TOPMOST), 0, 0, 0, 0, flags) };
        }
        screens() == self.screens
    }
}

struct Sheet {
    canvas: Canvas,
    window: HWND,
    dc: HDC,
    /// The picture the window shows, in `dc`, its pixels at `bits`.
    bitmap: HBITMAP,
    was: HGDIOBJ,
    bits: *mut u8,
    /// Whether the window has had its whole picture.
    whole: bool,
}

unsafe extern "system" fn sheet_proc(
    hwnd: HWND,
    msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    // SAFETY: as Windows gave them.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn window_over((left, top, width, height): (i32, i32, u32, u32)) -> Option<HWND> {
    // SAFETY: this program's own module.
    let instance: HINSTANCE = unsafe { GetModuleHandleW(None) }.ok()?.into();
    let class = WNDCLASSW {
        lpfnWndProc: Some(sheet_proc),
        hInstance: instance,
        lpszClassName: w!("PocketdeskDrawing"),
        ..Default::default()
    };
    // SAFETY: a whole class of static names; a second time it is refused,
    // and the first one is used.
    unsafe { RegisterClassW(&class) };
    // SAFETY: the class above, in this module.
    unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            w!("PocketdeskDrawing"),
            w!("Pocketdesk drawing"),
            WS_POPUP,
            left,
            top,
            width as i32,
            height as i32,
            None,
            None,
            Some(instance),
            None,
        )
    }
    .ok()
}

impl Sheet {
    fn over(place: Place) -> Option<Self> {
        let (_, _, width, height) = place.screen;
        let window = window_over(place.screen)?;
        // SAFETY: a memory context for the screen, let go in `drop`.
        let dc = unsafe { CreateCompatibleDC(None) };
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                // Its first row at the top.
                biHeight: -(height as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        // SAFETY: a whole header, and a local for the pixels' place.
        let bitmap =
            unsafe { CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) };
        let bitmap = match bitmap {
            Ok(bitmap) if !bits.is_null() => bitmap,
            _ => {
                // SAFETY: both made above, and used by nothing else.
                unsafe {
                    let _ = DeleteDC(dc);
                    let _ = DestroyWindow(window);
                }
                return None;
            }
        };
        // SAFETY: the bitmap was made for this context.
        let was = unsafe { SelectObject(dc, bitmap.into()) };
        Some(Self {
            canvas: Canvas::new(place, width, height),
            window,
            dc,
            bitmap,
            was,
            bits: bits.cast(),
            whole: false,
        })
    }

    /// Show what the canvas has in `area`.
    fn present(&mut self, area: Area) -> bool {
        let row = self.canvas.width as usize * 4;
        for y in area.top as usize..area.bottom as usize {
            let from = y * row + area.left as usize * 4;
            let pixels = &self.canvas.pixels[from..y * row + area.right as usize * 4];
            // SAFETY: the bitmap has the canvas's size, 4 bytes to a pixel
            // with no gap between rows, and `area` lies in it.
            unsafe {
                std::ptr::copy_nonoverlapping(pixels.as_ptr(), self.bits.add(from), pixels.len());
            }
        }
        let (left, top, width, height) = self.canvas.place().screen;
        let at = POINT { x: left, y: top };
        let size = SIZE {
            cx: width as i32,
            cy: height as i32,
        };
        let from = POINT::default();
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let changed = RECT {
            left: area.left as i32,
            top: area.top as i32,
            right: area.right as i32,
            bottom: area.bottom as i32,
        };
        let info = UPDATELAYEREDWINDOWINFO {
            cbSize: size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
            hdcDst: HDC::default(),
            pptDst: &at,
            psize: &size,
            hdcSrc: self.dc,
            pptSrc: &from,
            crKey: COLORREF(0),
            pblend: &blend,
            dwFlags: ULW_ALPHA,
            prcDirty: if self.whole {
                &changed
            } else {
                std::ptr::null()
            },
        };
        // SAFETY: each pointer is to a local that outlives the call.
        let shown = unsafe { UpdateLayeredWindowIndirect(self.window, &info) }.as_bool();
        self.whole |= shown;
        let flags = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW;
        // SAFETY: this thread's own window.
        let _ = unsafe { SetWindowPos(self.window, Some(HWND_TOPMOST), 0, 0, 0, 0, flags) };
        shown
    }
}

impl Drop for Sheet {
    fn drop(&mut self) {
        // SAFETY: made in `over` on this thread, and used by nothing else;
        // the bitmap leaves its context before it goes.
        unsafe {
            SelectObject(self.dc, self.was);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
            let _ = DestroyWindow(self.window);
        }
    }
}
