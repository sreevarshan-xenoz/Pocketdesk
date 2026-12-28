//! What is done to a picture on its way to a program: fitted into the size
//! it chose, whole and in the middle with black around, and put in its
//! layout. In integers, since it runs for every picture of a video call.

/// An NV12 picture: `height` rows of luma, then half as many of chroma
/// pairs, each row `width` bytes; both sides even.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    width: usize,
    height: usize,
    data: Vec<u8>,
}

/// The bytes of an NV12 picture.
pub fn nv12_len(width: usize, height: usize) -> usize {
    width * height * 3 / 2
}

impl Picture {
    /// `data` as a picture; `None` when it is not one of that size.
    pub fn new(width: usize, height: usize, data: Vec<u8>) -> Option<Self> {
        let even = width.is_multiple_of(2) && height.is_multiple_of(2);
        (even && width > 0 && height > 0 && data.len() == nv12_len(width, height)).then_some(Self {
            width,
            height,
            data,
        })
    }

    /// A black one, for while there is none. Sides are made even.
    pub fn black(width: usize, height: usize) -> Self {
        let (width, height) = ((width & !1).max(2), (height & !1).max(2));
        let mut data = vec![16; nv12_len(width, height)];
        data[width * height..].fill(128);
        Self {
            width,
            height,
            data,
        }
    }

    pub fn size(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    pub fn nv12(&self) -> &[u8] {
        &self.data
    }

    /// This picture whole in one of `width` by `height`, as large as it
    /// goes, in the middle of black.
    pub fn fitted(&self, width: usize, height: usize) -> Self {
        let mut out = Self::black(width, height);
        if out.size() == self.size() {
            return self.clone();
        }
        let (w, h) = inside(self.size(), out.size());
        // Whole chroma pairs and rows.
        let (left, top) = (((out.width - w) / 2) & !1, ((out.height - h) / 2) & !1);
        let (luma_in, chroma_in) = self.data.split_at(self.width * self.height);
        let (luma_out, chroma_out) = out.data.split_at_mut(out.width * out.height);
        let (across, down) = (steps(self.width, w), steps(self.height, h));
        for (row, at) in down.iter().enumerate() {
            let line = &mut luma_out[(top + row) * out.width + left..][..w];
            let (a, b) = two_rows(luma_in, self.width, *at);
            for (pixel, x) in line.iter_mut().zip(&across) {
                *pixel = blend(a, b, x.near, x.next, x.part, at.part);
            }
        }
        let (across, down) = (steps(self.width / 2, w / 2), steps(self.height / 2, h / 2));
        for (row, at) in down.iter().enumerate() {
            let line = &mut chroma_out[(top / 2 + row) * out.width + left..][..w];
            let (a, b) = two_rows(chroma_in, self.width, *at);
            for (pair, x) in line.as_chunks_mut::<2>().0.iter_mut().zip(&across) {
                for (part, value) in pair.iter_mut().enumerate() {
                    let (near, next) = (x.near * 2 + part, x.next * 2 + part);
                    *value = blend(a, b, near, next, x.part, at.part);
                }
            }
        }
        out
    }
}

/// The largest even size of `from`'s shape inside `to`.
fn inside(from: (usize, usize), to: (usize, usize)) -> (usize, usize) {
    let (w, h) = if from.0 * to.1 >= from.1 * to.0 {
        (to.0, from.1 * to.0 / from.0)
    } else {
        (from.0 * to.1 / from.1, to.1)
    };
    ((w & !1).max(2), (h & !1).max(2))
}

/// Where a pixel out comes from: between two in, `part` of 256 toward the
/// second.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Step {
    near: usize,
    next: usize,
    part: u32,
}

/// The [`Step`] of each of `to` pixels made from `from`, middle to middle.
fn steps(from: usize, to: usize) -> Vec<Step> {
    let last = from - 1;
    (0..to)
        .map(|at| {
            let middle = ((2 * at + 1) * from * 256 / (2 * to)).saturating_sub(128);
            let near = (middle / 256).min(last);
            Step {
                near,
                next: (near + 1).min(last),
                part: (middle % 256) as u32,
            }
        })
        .collect()
}

fn two_rows(plane: &[u8], width: usize, at: Step) -> (&[u8], &[u8]) {
    let row = |n: usize| &plane[n * width..][..width];
    (row(at.near), row(at.next))
}

fn blend(a: &[u8], b: &[u8], near: usize, next: usize, across: u32, down: u32) -> u8 {
    let mix = |row: &[u8]| u32::from(row[near]) * (256 - across) + u32::from(row[next]) * across;
    ((mix(a) * (256 - down) + mix(b) * down + (1 << 15)) >> 16) as u8
}

/// NV12 to YUY2 (Y0 U Y1 V a pixel pair), its rows `pitch` bytes apart in
/// `out`: each chroma pair serves the two rows it was sampled for. Nothing
/// is written when either is too small.
pub fn nv12_to_yuy2(nv12: &[u8], width: usize, height: usize, out: &mut [u8], pitch: usize) {
    if width == 0
        || height == 0
        || nv12.len() < nv12_len(width, height)
        || pitch < width * 2
        || out.len() < pitch * (height - 1) + width * 2
    {
        return;
    }
    let (luma, chroma) = nv12.split_at(width * height);
    for (row, line) in out.chunks_mut(pitch).take(height).enumerate() {
        let y = luma[row * width..][..width].as_chunks::<2>().0;
        let uv = chroma[(row / 2) * width..][..width].as_chunks::<2>().0;
        for ((out, y), uv) in line.as_chunks_mut::<4>().0.iter_mut().zip(y).zip(uv) {
            *out = [y[0], uv[0], y[1], uv[1]];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Luma `y` and chroma `u`, `v` all over.
    fn plain(width: usize, height: usize, [y, u, v]: [u8; 3]) -> Picture {
        let mut data = vec![y; width * height];
        data.extend([u, v].repeat(width * height / 4));
        Picture::new(width, height, data).unwrap()
    }

    fn luma(picture: &Picture, x: usize, y: usize) -> u8 {
        picture.data[y * picture.width + x]
    }

    fn chroma(picture: &Picture, x: usize, y: usize) -> [u8; 2] {
        let at = picture.width * picture.height + (y / 2) * picture.width + (x & !1);
        [picture.data[at], picture.data[at + 1]]
    }

    #[test]
    fn a_picture_has_its_size() {
        assert!(Picture::new(4, 2, vec![0; 12]).is_some());
        assert!(Picture::new(4, 2, vec![0; 11]).is_none());
        assert!(Picture::new(3, 2, vec![0; 9]).is_none());
        assert!(Picture::new(0, 0, Vec::new()).is_none());
    }

    #[test]
    fn a_picture_of_the_size_asked_for_is_left_as_it_is() {
        let mut picture = plain(1280, 720, [90, 100, 150]);
        picture.data[777] = 3;
        assert_eq!(picture.fitted(1280, 720), picture);
    }

    #[test]
    fn a_colour_stays_itself_at_any_size() {
        for (from, to) in [
            ((1920, 1080), (1280, 720)),
            ((1280, 720), (1920, 1080)),
            ((640, 360), (1280, 720)),
        ] {
            let fitted = plain(from.0, from.1, [201, 77, 166]).fitted(to.0, to.1);
            assert_eq!(fitted, plain(to.0, to.1, [201, 77, 166]), "{from:?}");
        }
    }

    #[test]
    fn a_phone_held_upright_stands_whole_between_black() {
        let fitted = plain(720, 1280, [200, 90, 170]).fitted(1280, 720);
        // 405 wide, made even, in the middle.
        for (x, inside) in [
            (0, false),
            (436, false),
            (438, true),
            (840, true),
            (844, false),
        ] {
            for y in [0, 360, 719] {
                let (light, colour) = if inside {
                    (200, [90, 170])
                } else {
                    (16, [128, 128])
                };
                assert_eq!(luma(&fitted, x, y), light, "{x},{y}");
                assert_eq!(chroma(&fitted, x, y), colour, "{x},{y}");
            }
        }
        // Wider than the picture asked for: black above and below.
        let fitted = plain(1920, 800, [200, 90, 170]).fitted(1280, 720);
        assert_eq!((luma(&fitted, 640, 90), luma(&fitted, 640, 94)), (16, 200));
        assert_eq!(
            (luma(&fitted, 640, 625), luma(&fitted, 640, 628)),
            (200, 16)
        );
    }

    #[test]
    fn what_is_left_stays_left_and_what_is_above_stays_above() {
        let (w, h) = (640, 360);
        let mut data: Vec<u8> = (0..w * h)
            .map(|at| ((at % w) * 100 / w + (at / w) * 100 / h) as u8)
            .collect();
        data.extend(vec![128; w * h / 2]);
        let fitted = Picture::new(w, h, data).unwrap().fitted(1280, 720);
        for (x, y) in [(3, 3), (1276, 3), (3, 716), (640, 360), (1000, 200)] {
            let want = (x * 100 / 1280 + y * 100 / 720) as i32;
            let got = i32::from(luma(&fitted, x, y));
            assert!((got - want).abs() <= 1, "{x},{y}: {got}, not {want}");
        }
    }

    #[test]
    fn odd_and_empty_sizes_are_made_whole() {
        assert_eq!(plain(1280, 720, [9; 3]).fitted(0, 0).size(), (2, 2));
        assert_eq!(plain(16, 1920, [9; 3]).fitted(101, 57).size(), (100, 56));
    }

    #[test]
    fn nv12_becomes_yuy2_rows_apart_as_asked() {
        let nv12 = [
            1, 2, 3, 4, //
            5, 6, 7, 8, //
            10, 20, 30, 40,
        ];
        let mut out = [0; 18];
        nv12_to_yuy2(&nv12, 4, 2, &mut out, 10);
        assert_eq!(out[..8], [1, 10, 2, 20, 3, 30, 4, 40]);
        assert_eq!(out[8..10], [0, 0], "between the rows");
        assert_eq!(out[10..], [5, 10, 6, 20, 7, 30, 8, 40]);
        let mut small = [0; 17];
        nv12_to_yuy2(&nv12, 4, 2, &mut small, 10);
        assert_eq!(small, [0; 17]);
    }
}
