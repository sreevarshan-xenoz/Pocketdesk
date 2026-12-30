//! The clear sheet over a screen that a phone's drawing is painted on, on
//! Wayland compositors with the layer shell: above every window as the
//! laser dot is ([`super::laser_dot`]), and no press or key goes to it.
//! There is one only while something is drawn there.

use std::os::unix::fs::FileExt;
use std::time::{Duration, Instant};

use wayland_client::Proxy;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::{
    Anchor, ZwlrLayerSurfaceV1,
};

use super::drawing::{Area, Canvas, Drawing, Place, Stroke};
use super::laser_dot::{Overlay, SharedPicture, shared_picture};

/// How often the screens are read again.
const LOOK: Duration = Duration::from_millis(500);

/// A screen: its number for [`Overlay::surface`], its place, and how many
/// pixels it has to a logical one.
type Found = (usize, Place, i32);

/// The screens a drawing is on, each with a sheet once it has a stroke.
pub struct Sheets {
    places: Vec<Found>,
    read: Instant,
    sheets: Vec<Sheet>,
}

/// The screens as they are now; `None` where nothing can be drawn on them.
fn screens() -> Option<Vec<Found>> {
    let found = Overlay::open()?.screens_by_output();
    let rect = |s: &super::laser_dot::Screen| {
        (s.left, s.top, s.width.max(0) as u32, s.height.max(0) as u32)
    };
    let layout = Place::around(found.iter().map(|(_, s, _)| rect(s)))?;
    let place = |s| Place {
        layout,
        screen: rect(s),
    };
    Some(
        found
            .iter()
            .map(|(at, s, scale)| (*at, place(s), *scale))
            .collect(),
    )
}

struct Sheet {
    /// Which of the places it is over.
    of: usize,
    canvas: Canvas,
    overlay: Overlay,
    surface: WlSurface,
    layer: ZwlrLayerSurfaceV1,
    picture: SharedPicture,
}

impl Sheets {
    /// The screens as they are now, with no sheet yet; `None` where there
    /// is nothing to draw on.
    pub fn open() -> Option<Self> {
        Some(Self {
            places: screens()?,
            read: Instant::now(),
            sheets: Vec::new(),
        })
    }

    /// Show `drawing`, which `changed`. False when a screen would not take
    /// it (it is gone, or has another size).
    pub fn show(&mut self, drawing: &Drawing, changed: &[Stroke]) -> bool {
        for of in 0..self.places.len() {
            let place = self.places[of].1;
            if !changed.iter().any(|s| place.has(s.start)) {
                continue;
            }
            let at = match self.sheets.iter().position(|s| s.of == of) {
                Some(at) => at,
                None => {
                    let Some(sheet) = Sheet::over(of, self.places[of]) else {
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

    /// Whether the screens are as they were, and each sheet too.
    pub fn stand(&mut self) -> bool {
        if self.read.elapsed() >= LOOK {
            self.read = Instant::now();
            if screens().as_ref() != Some(&self.places) {
                return false;
            }
        }
        self.sheets.iter_mut().all(Sheet::stands)
    }
}

impl Sheet {
    fn over(of: usize, (output, place, scale): Found) -> Option<Self> {
        let mut overlay = Overlay::open()?;
        let qh = overlay.queue.handle();
        let (_, _, width, height) = place.screen;
        let (surface, layer, serial) = overlay.surface(output, "pocketdesk-drawing", |layer| {
            layer.set_anchor(Anchor::all());
            layer.set_size(0, 0);
        })?;
        if overlay.state.size != (width, height) {
            return None;
        }
        // As fine as the screen, where the compositor takes it so.
        let scale = if surface.version() >= 3 { scale } else { 1 };
        let canvas = Canvas::new(place, width * scale as u32, height * scale as u32);
        let size = (canvas.width, canvas.height);
        let picture = shared_picture(&overlay.shm, &qh, size, &canvas.pixels)?;
        layer.ack_configure(serial);
        surface.set_buffer_scale(scale);
        surface.attach(Some(&picture.2), 0, 0);
        surface.commit();
        overlay.conn.flush().ok()?;
        Some(Self {
            of,
            canvas,
            overlay,
            surface,
            layer,
            picture,
        })
    }

    fn stands(&mut self) -> bool {
        self.overlay.read();
        if let Some(serial) = self.overlay.state.configure.take() {
            self.layer.ack_configure(serial);
        }
        let (_, _, width, height) = self.canvas.place().screen;
        !self.overlay.state.closed && self.overlay.state.size == (width, height)
    }

    /// Give the compositor what the canvas has in `area`. It may still be
    /// reading the picture: whatever is written is said to have changed, so
    /// it reads that again.
    fn present(&mut self, area: Area) -> bool {
        if !self.stands() {
            return false;
        }
        let row = self.canvas.width as usize * 4;
        for y in area.top as usize..area.bottom as usize {
            let (from, to) = (
                y * row + area.left as usize * 4,
                y * row + area.right as usize * 4,
            );
            let written = self
                .picture
                .0
                .write_all_at(&self.canvas.pixels[from..to], from as u64);
            if written.is_err() {
                return false;
            }
        }
        self.surface.attach(Some(&self.picture.2), 0, 0);
        self.surface.damage_buffer(
            area.left as i32,
            area.top as i32,
            area.width() as i32,
            area.height() as i32,
        );
        self.surface.commit();
        self.overlay.conn.flush().is_ok()
    }
}

impl Drop for Sheet {
    fn drop(&mut self) {
        // Its connection goes with it, which takes the rest.
        self.layer.destroy();
        self.surface.destroy();
        let _ = self.overlay.conn.flush();
    }
}
