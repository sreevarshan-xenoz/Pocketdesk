//! What a phone draws over the computer's screen: lines and arrows, for a
//! talk or to show someone something. Here are the steps it sends
//! ([`DrawStep`]), what they add up to ([`Drawing`]) and its painting
//! ([`Canvas`]), kept apart from the screen so they are tested; the server
//! shows it above every window.
//!
//! A point is where a touch would land ([`super::InputPacket::MouseMoveAbs`]):
//! `0..=65535` per axis, over the shown screen as the phone sends it and
//! over the computer's whole layout once the session placed it.

/// A rectangle as `(x, y, width, height)`.
pub type Rect = (i32, i32, u32, u32);

/// A point, `0..=65535` per axis.
pub type Point = (u16, u16);

/// The most points one step has.
pub const STEP_POINTS: usize = 64;

/// The most strokes and points of a session kept: the oldest go first.
const MOST_STROKES: usize = 500;
const MOST_POINTS: usize = 60_000;
/// And how long they are together, as an axis' whole length is 65536: what
/// their painting costs.
const MOST_LENGTH: u64 = 400 * 65_536;

/// The colours, as the phone numbers them: red, yellow, green, blue, white,
/// black.
const COLOURS: [(u8, u8, u8); 6] = [
    (230, 30, 40),
    (255, 212, 0),
    (29, 185, 84),
    (47, 128, 255),
    (255, 255, 255),
    (0, 0, 0),
];

/// The widths in pixels on a screen of 1080 lines.
const WIDTHS: [f32; 3] = [3.0, 6.0, 12.0];

const STEP_CLEAR: u8 = 0;
const STEP_UNDO: u8 = 1;
const STEP_LINE: u8 = 2;
const STEP_ARROW: u8 = 3;

/// One step of a drawing, as the phone sends it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DrawStep {
    /// Take all of this session's strokes away.
    Clear,
    /// Take its newest one away.
    Undo,
    /// Begin the line `stroke`, or go on with it.
    Line {
        stroke: u16,
        colour: u8,
        width: u8,
        points: Vec<Point>,
    },
    /// Put the arrow `stroke` there, in place of where it was.
    Arrow {
        stroke: u16,
        colour: u8,
        width: u8,
        from: Point,
        to: Point,
    },
}

impl DrawStep {
    /// The step's bytes, after the packet's tag.
    pub fn encode(&self, buf: &mut Vec<u8>) {
        let mut stroke = |kind: u8, stroke: u16, colour: u8, width: u8, points: &[Point]| {
            buf.push(kind);
            buf.extend_from_slice(&stroke.to_le_bytes());
            buf.extend_from_slice(&[colour, width]);
            for (x, y) in points {
                buf.extend_from_slice(&x.to_le_bytes());
                buf.extend_from_slice(&y.to_le_bytes());
            }
        };
        match self {
            Self::Clear => buf.push(STEP_CLEAR),
            Self::Undo => buf.push(STEP_UNDO),
            Self::Line {
                stroke: id,
                colour,
                width,
                points,
            } => stroke(STEP_LINE, *id, *colour, *width, points),
            Self::Arrow {
                stroke: id,
                colour,
                width,
                from,
                to,
            } => stroke(STEP_ARROW, *id, *colour, *width, &[*from, *to]),
        }
    }

    /// The step in `data`, the packet without its tag.
    pub fn decode(data: &[u8]) -> anyhow::Result<Self> {
        let (&kind, rest) = data
            .split_first()
            .ok_or_else(|| anyhow::anyhow!("Draw packet is empty"))?;
        if matches!(kind, STEP_CLEAR | STEP_UNDO) {
            anyhow::ensure!(rest.is_empty(), "Draw step has more than its kind");
            return Ok(if kind == STEP_CLEAR {
                Self::Clear
            } else {
                Self::Undo
            });
        }
        anyhow::ensure!(
            matches!(kind, STEP_LINE | STEP_ARROW),
            "Unknown draw step {kind}"
        );
        anyhow::ensure!(
            rest.len() >= 8 && rest.len().is_multiple_of(4),
            "Draw step's points are cut"
        );
        let stroke = u16::from_le_bytes([rest[0], rest[1]]);
        let (colour, width) = (rest[2], rest[3]);
        let points: Vec<Point> = rest[4..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| {
                (
                    u16::from_le_bytes([p[0], p[1]]),
                    u16::from_le_bytes([p[2], p[3]]),
                )
            })
            .collect();
        anyhow::ensure!(points.len() <= STEP_POINTS, "Draw step has too many points");
        if kind == STEP_LINE {
            return Ok(Self::Line {
                stroke,
                colour,
                width,
                points,
            });
        }
        let [from, to] = points[..] else {
            anyhow::bail!("An arrow has two points");
        };
        Ok(Self::Arrow {
            stroke,
            colour,
            width,
            from,
            to,
        })
    }

    /// The step with each of its points `placed` elsewhere.
    pub fn placed(mut self, mut placed: impl FnMut(Point) -> Point) -> Self {
        match &mut self {
            Self::Clear | Self::Undo => {}
            Self::Line { points, .. } => points.iter_mut().for_each(|p| *p = placed(*p)),
            Self::Arrow { from, to, .. } => {
                *from = placed(*from);
                *to = placed(*to);
            }
        }
        self
    }
}

/// A line or an arrow, or the part of one that changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stroke {
    session: u64,
    id: u16,
    colour: u8,
    width: u8,
    arrow: bool,
    /// Where it began: the screen there has all of it.
    pub start: Point,
    points: Vec<Point>,
}

/// How long the line through `points` is, the longer axis of each part.
fn length(points: &[Point]) -> u64 {
    let part = |p: &[Point]| p[0].0.abs_diff(p[1].0).max(p[0].1.abs_diff(p[1].1));
    points.windows(2).map(|p| u64::from(part(p))).sum()
}

/// All that is drawn now, by every session.
#[derive(Debug, Default)]
pub struct Drawing {
    strokes: Vec<Stroke>,
}

impl Drawing {
    pub fn is_empty(&self) -> bool {
        self.strokes.is_empty()
    }

    /// Do `session`'s `step`; what looks different after it.
    pub fn step(&mut self, session: u64, step: DrawStep) -> Vec<Stroke> {
        match step {
            DrawStep::Clear => self.take(|s| s.session == session),
            DrawStep::Undo => {
                let newest = self.strokes.iter().rposition(|s| s.session == session);
                newest
                    .map(|at| self.strokes.remove(at))
                    .into_iter()
                    .collect()
            }
            DrawStep::Line {
                stroke: id,
                colour,
                width,
                points,
            } => {
                let Some(&start) = points.first() else {
                    return Vec::new();
                };
                let going_on = self
                    .strokes
                    .iter_mut()
                    .rfind(|s| s.session == session)
                    .filter(|s| s.id == id && !s.arrow);
                let mut changed = match going_on {
                    // One line without an end is held as well.
                    Some(line)
                        if line.points.len() + points.len() > MOST_POINTS
                            || length(&line.points) > MOST_LENGTH =>
                    {
                        return Vec::new();
                    }
                    Some(line) => {
                        // From its last point on.
                        let from = line.points.len().saturating_sub(1);
                        line.points.extend(points);
                        vec![Stroke {
                            points: line.points[from..].to_vec(),
                            ..line.clone()
                        }]
                    }
                    None => {
                        let line = Stroke {
                            session,
                            id,
                            colour,
                            width,
                            arrow: false,
                            start,
                            points,
                        };
                        self.strokes.push(line.clone());
                        vec![line]
                    }
                };
                changed.extend(self.hold_back(session));
                changed
            }
            DrawStep::Arrow {
                stroke: id,
                colour,
                width,
                from,
                to,
            } => {
                let arrow = Stroke {
                    session,
                    id,
                    colour,
                    width,
                    arrow: true,
                    start: from,
                    points: vec![from, to],
                };
                let mut changed = vec![arrow.clone()];
                let there = self
                    .strokes
                    .iter_mut()
                    .rfind(|s| s.session == session)
                    .filter(|s| s.id == id && s.arrow);
                match there {
                    Some(there) => changed.push(std::mem::replace(there, arrow)),
                    None => self.strokes.push(arrow),
                }
                changed.extend(self.hold_back(session));
                changed
            }
        }
    }

    /// Take the strokes of every session that is not `live` away.
    pub fn keep(&mut self, live: &[u64]) -> Vec<Stroke> {
        self.take(|s| !live.contains(&s.session))
    }

    fn take(&mut self, which: impl Fn(&Stroke) -> bool) -> Vec<Stroke> {
        self.strokes.extract_if(.., |s| which(s)).collect()
    }

    /// Take the oldest of `session` away while it has too much, but its
    /// newest: no other session's.
    fn hold_back(&mut self, session: u64) -> Vec<Stroke> {
        let own = || self.strokes.iter().filter(|s| s.session == session);
        let mut left = own().count();
        let mut points: usize = own().map(|s| s.points.len()).sum();
        let mut long: u64 = own().map(|s| length(&s.points)).sum();
        self.strokes
            .extract_if(.., |s| {
                let over = left > MOST_STROKES || points > MOST_POINTS || long > MOST_LENGTH;
                let goes = s.session == session && left > 1 && over;
                if goes {
                    left -= 1;
                    points -= s.points.len();
                    long -= length(&s.points);
                }
                goes
            })
            .collect()
    }
}

/// A box of a canvas in pixels, its right and bottom not in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub left: u32,
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
}

impl Area {
    pub fn width(&self) -> u32 {
        self.right - self.left
    }

    pub fn height(&self) -> u32 {
        self.bottom - self.top
    }

    /// The box around both.
    pub fn with(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }
}

/// Where a screen lies in the layout the points are over, in the units the
/// layout is said in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub layout: Rect,
    pub screen: Rect,
}

impl Place {
    /// The box around `screens`: the layout they make.
    pub fn around(screens: impl IntoIterator<Item = Rect>) -> Option<Rect> {
        screens.into_iter().reduce(|a, b| {
            let (left, top) = (a.0.min(b.0), a.1.min(b.1));
            let end = |start: i32, length: u32| i64::from(start) + i64::from(length);
            let right = end(a.0, a.2).max(end(b.0, b.2));
            let bottom = end(a.1, a.3).max(end(b.1, b.3));
            let (width, height) = (right - i64::from(left), bottom - i64::from(top));
            (left, top, width as u32, height as u32)
        })
    }

    /// Whether the screen has `point`.
    pub fn has(&self, point: Point) -> bool {
        let (x, y) = self.of(point);
        let (_, _, width, height) = self.screen;
        x >= 0.0 && y >= 0.0 && x < f64::from(width) && y < f64::from(height)
    }

    /// `point` from the screen's top left, in the layout's units.
    fn of(&self, point: Point) -> (f64, f64) {
        let axis = |norm: u16, start: i32, len: u32, from: i32| {
            f64::from(start) + (f64::from(norm) + 0.5) / 65536.0 * f64::from(len) - f64::from(from)
        };
        (
            axis(point.0, self.layout.0, self.layout.2, self.screen.0),
            axis(point.1, self.layout.1, self.layout.3, self.screen.1),
        )
    }
}

/// A place on a canvas, and a straight part of a stroke there.
type Spot = (f32, f32);
type Line = (Spot, Spot);

/// The picture over one screen: premultiplied ARGB8888, blue first.
pub struct Canvas {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    place: Place,
}

impl Canvas {
    /// A clear one for the screen at `place`, `width` by `height` pixels.
    pub fn new(place: Place, width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            pixels: vec![0; width as usize * height as usize * 4],
            place,
        }
    }

    pub fn place(&self) -> Place {
        self.place
    }

    /// Whether it is for the screen that has `stroke`.
    fn has(&self, stroke: &Stroke) -> bool {
        self.place.has(stroke.start)
    }

    /// Paint `drawing` anew where `changed` was or is; the box to show, if
    /// any of it is on this screen.
    pub fn paint(&mut self, drawing: &Drawing, changed: &[Stroke]) -> Option<Area> {
        let area = changed
            .iter()
            .filter(|s| self.has(s))
            .filter_map(|s| self.around(&self.lines(s), self.radius(s)))
            .reduce(Area::with)?;
        let row = self.width as usize * 4;
        for y in area.top as usize..area.bottom as usize {
            self.pixels[y * row + area.left as usize * 4..y * row + area.right as usize * 4]
                .fill(0);
        }
        let place = self.place;
        for stroke in drawing.strokes.iter().filter(|s| place.has(s.start)) {
            let radius = self.radius(stroke);
            let lines = self.lines(stroke);
            let beside = |own: Area| {
                own.left >= area.right
                    || own.right <= area.left
                    || own.top >= area.bottom
                    || own.bottom <= area.top
            };
            if self.around(&lines, radius).is_none_or(beside) {
                continue;
            }
            let colour = COLOURS[usize::from(stroke.colour).min(COLOURS.len() - 1)];
            for line in lines {
                self.line(line, radius, colour, area);
            }
        }
        Some(area)
    }

    fn radius(&self, stroke: &Stroke) -> f32 {
        let width = WIDTHS[usize::from(stroke.width).min(WIDTHS.len() - 1)];
        (width * self.height as f32 / 1080.0).max(2.0) / 2.0
    }

    /// A stroke's straight parts, in pixels; an arrow has its head's too.
    fn lines(&self, stroke: &Stroke) -> Vec<Line> {
        let (_, _, width, height) = self.place.screen;
        let across = f64::from(self.width) / f64::from(width.max(1));
        let down = f64::from(self.height) / f64::from(height.max(1));
        let points: Vec<Spot> = stroke
            .points
            .iter()
            .map(|p| self.place.of(*p))
            .map(|(x, y)| ((x * across) as f32, (y * down) as f32))
            .collect();
        let mut lines: Vec<_> = points.windows(2).map(|p| (p[0], p[1])).collect();
        match points[..] {
            // A tap is a dot.
            [only] => lines.push((only, only)),
            [from, to] if stroke.arrow => {
                let (dx, dy) = (from.0 - to.0, from.1 - to.1);
                let length = dx.hypot(dy);
                if length > 0.0 {
                    let head = (self.radius(stroke) * 7.0 + 8.0).min(length);
                    let (ux, uy) = (dx / length * head, dy / length * head);
                    for turn in [0.5_f32, -0.5] {
                        let (sin, cos) = turn.sin_cos();
                        let end = (to.0 + ux * cos - uy * sin, to.1 + ux * sin + uy * cos);
                        lines.push((to, end));
                    }
                }
            }
            _ => {}
        }
        lines
    }

    /// The box around `lines`, `radius` wide to each side, on the canvas.
    fn around(&self, lines: &[Line], radius: f32) -> Option<Area> {
        let ends = || lines.iter().flat_map(|(a, b)| [*a, *b]);
        let (mut low, mut high) = (ends().next()?, ends().next()?);
        for (x, y) in ends() {
            low = (low.0.min(x), low.1.min(y));
            high = (high.0.max(x), high.1.max(y));
        }
        let edge = radius + 1.0;
        let first = |v: f32| (v - edge).floor().max(0.0) as u32;
        let last = |v: f32, side: u32| ((v + edge).ceil().max(0.0) as u32).min(side);
        let area = Area {
            left: first(low.0),
            top: first(low.1),
            right: last(high.0, self.width),
            bottom: last(high.1, self.height),
        };
        (area.left < area.right && area.top < area.bottom).then_some(area)
    }

    /// A line with round ends, only within `area`, its edge
    /// softened by a pixel.
    fn line(&mut self, (a, b): Line, radius: f32, colour: (u8, u8, u8), area: Area) {
        let Some(own) = self.around(&[(a, b)], radius) else {
            return;
        };
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let squared = dx * dx + dy * dy;
        let edge = radius + 1.0;
        for y in own.top.max(area.top)..own.bottom.min(area.bottom) {
            let py = y as f32 + 0.5;
            // The part of the line near this row, so that a long one does
            // not cost its whole box.
            let near = if dy.abs() < f32::EPSILON {
                (0.0, 1.0)
            } else {
                let ends = ((py - edge - a.1) / dy, (py + edge - a.1) / dy);
                (
                    ends.0.min(ends.1).clamp(0.0, 1.0),
                    ends.0.max(ends.1).clamp(0.0, 1.0),
                )
            };
            let xs = (a.0 + dx * near.0, a.0 + dx * near.1);
            let from = (xs.0.min(xs.1) - edge).floor().max(area.left as f32) as u32;
            let to = (xs.0.max(xs.1) + edge).ceil().max(0.0) as u32;
            for x in from..to.min(area.right) {
                let px = x as f32 + 0.5;
                let along = if squared > 0.0 {
                    (((px - a.0) * dx + (py - a.1) * dy) / squared).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let away = (px - a.0 - dx * along).hypot(py - a.1 - dy * along);
                let cover = (radius + 0.5 - away).clamp(0.0, 1.0);
                if cover > 0.0 {
                    let at = (y as usize * self.width as usize + x as usize) * 4;
                    over(&mut self.pixels[at..at + 4], colour, cover);
                }
            }
        }
    }
}

/// `colour` laid over a premultiplied pixel where it covers `cover` of it.
fn over(pixel: &mut [u8], colour: (u8, u8, u8), cover: f32) {
    let parts = [colour.2, colour.1, colour.0, 255];
    for (was, new) in pixel.iter_mut().zip(parts) {
        *was = (f32::from(new) * cover + f32::from(*was) * (1.0 - cover)).round() as u8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(stroke: u16, points: &[Point]) -> DrawStep {
        DrawStep::Line {
            stroke,
            colour: 0,
            width: 1,
            points: points.to_vec(),
        }
    }

    fn arrow(stroke: u16, from: Point, to: Point) -> DrawStep {
        DrawStep::Arrow {
            stroke,
            colour: 3,
            width: 1,
            from,
            to,
        }
    }

    #[test]
    fn steps_go_both_ways() {
        let steps = [
            (DrawStep::Clear, 1),
            (DrawStep::Undo, 1),
            (line(700, &[(1, 2), (65535, 0), (300, 4)]), 17),
            (arrow(2, (9, 8), (7, 6)), 13),
        ];
        for (step, length) in steps {
            let mut data = Vec::new();
            step.encode(&mut data);
            assert_eq!(data.len(), length);
            assert_eq!(DrawStep::decode(&data).unwrap(), step);
            data.push(0);
            assert!(DrawStep::decode(&data).is_err(), "too long: {step:?}");
        }
        let mut most = Vec::new();
        line(1, &[(1, 1); STEP_POINTS]).encode(&mut most);
        assert!(DrawStep::decode(&most).is_ok());
        most.extend([0; 4]);
        for wrong in [
            &most[..],
            &[],
            &[9],
            &[2, 0, 0, 0, 0],
            &[3, 0, 0, 0, 0, 1, 1, 1, 1],
        ] {
            assert!(DrawStep::decode(wrong).is_err());
        }
    }

    #[test]
    fn a_line_goes_on_and_only_its_new_part_changed() {
        let mut drawing = Drawing::default();
        assert_eq!(drawing.step(1, line(5, &[(0, 0), (10, 0)])).len(), 1);
        let changed = drawing.step(1, line(5, &[(20, 0)]));
        assert_eq!(changed[0].points, [(10, 0), (20, 0)]);
        assert_eq!(changed[0].start, (0, 0));
        assert_eq!(drawing.strokes.len(), 1);
        // Another one's of the same number is another line.
        drawing.step(2, line(5, &[(1, 1)]));
        drawing.step(1, line(5, &[(30, 0)]));
        assert_eq!(drawing.strokes.len(), 2);
        assert!(drawing.step(1, line(6, &[])).is_empty());
    }

    #[test]
    fn an_arrow_is_moved_not_added() {
        let mut drawing = Drawing::default();
        drawing.step(1, arrow(1, (0, 0), (5, 5)));
        let changed = drawing.step(1, arrow(1, (0, 0), (9, 9)));
        assert_eq!(changed.len(), 2, "where it is and where it was");
        assert_eq!(drawing.strokes.len(), 1);
        assert_eq!(drawing.strokes[0].points, [(0, 0), (9, 9)]);
    }

    #[test]
    fn undo_and_clear_take_only_ones_own_and_an_end_takes_the_rest() {
        let mut drawing = Drawing::default();
        for (session, stroke) in [(1, 1), (1, 2), (2, 1), (3, 1)] {
            drawing.step(session, line(stroke, &[(0, 0)]));
        }
        let undone = drawing.step(1, DrawStep::Undo);
        assert_eq!((undone[0].session, undone[0].id), (1, 2));
        assert_eq!(drawing.step(1, DrawStep::Clear).len(), 1);
        assert!(drawing.step(1, DrawStep::Undo).is_empty());
        assert_eq!(drawing.keep(&[3, 9]).len(), 1);
        assert_eq!(drawing.strokes[0].session, 3);
        drawing.keep(&[]);
        assert!(drawing.is_empty());
    }

    #[test]
    fn too_much_takes_the_oldest_away() {
        let mut drawing = Drawing::default();
        for n in 0..MOST_STROKES as u16 {
            drawing.step(1, line(n, &[(n, 0)]));
        }
        let changed = drawing.step(1, line(9999, &[(1, 1)]));
        assert_eq!(changed.len(), 2);
        assert_eq!(changed[1].start, (0, 0), "the first one went");
        assert_eq!(drawing.strokes.len(), MOST_STROKES);
        for _ in 0..MOST_POINTS / STEP_POINTS + 5 {
            drawing.step(1, line(9999, &[(3, 3); STEP_POINTS]));
        }
        assert!(drawing.strokes.len() < MOST_STROKES / 2, "older ones went");
        let points: usize = drawing.strokes.iter().map(|s| s.points.len()).sum();
        assert!(points <= MOST_POINTS);
    }

    #[test]
    fn a_session_with_too_much_takes_nothing_of_another() {
        let mut drawing = Drawing::default();
        drawing.step(2, line(1, &[(5, 5)]));
        let across = [(0, 0), (65_535, 0)].repeat(STEP_POINTS / 2);
        for n in 0..20 {
            drawing.step(1, line(n, &across));
        }
        assert!(drawing.strokes.iter().any(|s| s.session == 2));
        let long: u64 = drawing.strokes.iter().map(|s| length(&s.points)).sum();
        assert!(long <= MOST_LENGTH && drawing.strokes.len() > 5);
        // One line without an end stops growing.
        for _ in 0..50 {
            drawing.step(1, line(99, &across));
        }
        let last = drawing.strokes.last().unwrap();
        assert!(length(&last.points) <= MOST_LENGTH + (STEP_POINTS as u64) * 65_536);
    }

    /// Two screens side by side, the right one's canvas.
    fn right() -> Canvas {
        let place = Place {
            layout: (0, 0, 200, 100),
            screen: (100, 0, 100, 100),
        };
        Canvas::new(place, 200, 200)
    }

    fn alpha(canvas: &Canvas, x: u32, y: u32) -> u8 {
        canvas.pixels[((y * canvas.width + x) * 4 + 3) as usize]
    }

    #[test]
    fn a_stroke_is_painted_on_the_screen_it_began_on() {
        let (mut canvas, mut drawing) = (right(), Drawing::default());
        // Across the left screen only.
        let other = drawing.step(1, line(1, &[(0, 32768), (30000, 32768)]));
        assert_eq!(canvas.paint(&drawing, &other), None);
        // From the middle of the right one to its right edge.
        let changed = drawing.step(1, line(2, &[(49152, 32768), (65535, 32768)]));
        let area = canvas.paint(&drawing, &changed).unwrap();
        assert!(area.left < 100 && area.right == 200);
        assert!(area.top < 100 && area.bottom > 100 && area.height() < 10);
        assert_eq!(alpha(&canvas, 150, 100), 255);
        assert_eq!(alpha(&canvas, 150, 110), 0);
        assert_eq!(alpha(&canvas, 50, 100), 0);
        let at = (100 * 200 + 150) * 4;
        assert_eq!(canvas.pixels[at..at + 4], [40, 30, 230, 255], "red");
    }

    #[test]
    fn what_was_under_a_taken_stroke_stays() {
        let (mut canvas, mut drawing) = (right(), Drawing::default());
        let first = drawing.step(1, line(1, &[(33000, 32768), (65000, 32768)]));
        canvas.paint(&drawing, &first);
        let before = canvas.pixels.clone();
        let cross = drawing.step(1, arrow(2, (49152, 5000), (49152, 60000)));
        canvas.paint(&drawing, &cross);
        assert_ne!(canvas.pixels, before);
        let undone = drawing.step(1, DrawStep::Undo);
        canvas.paint(&drawing, &undone);
        assert_eq!(canvas.pixels, before);
        let gone = drawing.keep(&[]);
        canvas.paint(&drawing, &gone);
        assert!(canvas.pixels.iter().all(|b| *b == 0));
    }

    #[test]
    fn a_line_painted_in_parts_looks_as_one_painted_whole() {
        let points: Vec<Point> = (0..40)
            .map(|n| (34000 + n * 700, 8000 + (n * n) * 30))
            .collect();
        let (mut parts, mut drawing) = (right(), Drawing::default());
        for two in points.chunks(2) {
            let changed = drawing.step(1, line(1, two));
            parts.paint(&drawing, &changed);
        }
        let mut whole = right();
        whole.paint(&drawing, &drawing.strokes.clone());
        assert_eq!(parts.pixels, whole.pixels);
    }

    #[test]
    fn a_tap_is_a_dot_and_nothing_is_painted_beside_the_canvas() {
        let (mut canvas, mut drawing) = (right(), Drawing::default());
        for (n, at) in [(65535, 65535), (32768, 0), (32768, 65535)]
            .into_iter()
            .enumerate()
        {
            let changed = drawing.step(1, line(n as u16, &[at]));
            assert!(canvas.paint(&drawing, &changed).is_some());
        }
        assert!(alpha(&canvas, 199, 199) > 0);
        // An arrow without a length has no head.
        let changed = drawing.step(1, arrow(9, (49152, 32768), (49152, 32768)));
        assert!(canvas.paint(&drawing, &changed).is_some());
        assert!(alpha(&canvas, 100, 100) > 128);
    }
}
