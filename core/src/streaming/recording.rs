//! A session kept as a video: the pictures and the sound as the computer
//! sent them, in an MP4, with nothing coded again. A file's header says how
//! its pictures are read, and many players look nowhere else: when that
//! changes, with the size, the codec or the encoder, another file starts.

use std::io::{self, Seek, SeekFrom, Write};
use std::time::{Duration, Instant};

use super::h264_sps::{self, Bits, nal_units, unescape};

/// Units of time a second, of the pictures and of the sound.
const VIDEO_SCALE: u64 = 90_000;
const SOUND_SCALE: u64 = 48_000;

/// A packet of sound: 20 ms.
const PACKET: u64 = SOUND_SCALE / 50;
/// One with no sound in it, for where the computer sent none.
const SILENCE: &[u8] = &[0xfc, 0xff, 0xfe];
/// Sound this many packets before its picture is brought back to it at once,
/// by silence: less is how packets come over a network, one late, the next
/// with it.
const OFF: u64 = 10;
/// Sound is never later than its picture by more than this many packets: the
/// rest is left out, such as what waited in a network that had stopped.
const LATE: u64 = 2;
/// Sound that stayed before its picture through this many packets has lost
/// time that no later packet makes up, as a clock that runs slower does.
const LOOK: u32 = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Codec {
    H264,
    H265,
}

/// What a file's pictures are: read from a keyframe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shape {
    pub codec: Codec,
    pub width: u16,
    pub height: u16,
}

/// A keyframe's parameter sets, as the file's header has them.
struct Sets<'a> {
    shape: Shape,
    vps: &'a [u8],
    sps: &'a [u8],
    pps: &'a [u8],
}

/// The parameter sets at the start of the keyframe `unit` (Annex B).
fn sets(unit: &[u8]) -> Option<Sets<'_>> {
    let nals: Vec<&[u8]> = nal_units(unit).filter(|n| n.len() > 2).collect();
    let find = |is: &dyn Fn(u8) -> bool| nals.iter().find(|n| is(n[0])).copied();
    // An H.265 one starts with a VPS, whose type no H.264 unit has here.
    let hevc = |kind: u8| find(&move |b| (b >> 1) & 0x3f == kind);
    if let (Some(vps), Some(sps), Some(pps)) = (hevc(32), hevc(33), hevc(34)) {
        let (width, height, _) = hevc_shape(sps)?;
        let codec = Codec::H265;
        let shape = Shape {
            codec,
            width,
            height,
        };
        return Some(Sets {
            shape,
            vps,
            sps,
            pps,
        });
    }
    let avc = |kind: u8| find(&move |b| b & 0x1f == kind);
    let (sps, pps) = (avc(7)?, avc(8)?);
    let (width, height) = h264_sps::picture_size(unit)?;
    let codec = Codec::H264;
    let shape = Shape {
        codec,
        width,
        height,
    };
    Some(Sets {
        shape,
        vps: &[],
        sps,
        pps,
    })
}

/// The chroma and the depths over 8 bits that the H.264 SPS of a High
/// profile says; none for the others.
fn high_details(sps: &[u8]) -> Option<(u8, u8, u8)> {
    if !matches!(sps.get(1)?, 100 | 110 | 122 | 244) {
        return None;
    }
    let rbsp = unescape(sps.get(4..)?);
    let mut r = Bits::new(&rbsp);
    r.ue()?; // its own number
    let chroma = r.ue()?.min(3) as u8;
    if chroma == 3 {
        r.bit()?;
    }
    Some((chroma, r.ue()?.min(7) as u8, r.ue()?.min(7) as u8))
}

/// What an H.265 SPS says beside the size.
struct HevcDetails {
    /// From its profile to its level, as the file's header has them too.
    profile: [u8; 12],
    layers: u32,
    nested: u32,
    chroma: u32,
    luma_depth: u32,
    chroma_depth: u32,
}

fn hevc_shape(sps: &[u8]) -> Option<(u16, u16, HevcDetails)> {
    let rbsp = unescape(sps.get(2..)?);
    let profile: [u8; 12] = rbsp.get(1..13)?.try_into().ok()?;
    let mut r = Bits::new(&rbsp);
    r.bits(4)?; // the VPS
    let more_layers = r.bits(3)?;
    let nested = r.bit()?;
    for _ in 0..12 {
        r.bits(8)?;
    }
    let mut each = Vec::new();
    for _ in 0..more_layers {
        each.push((r.bit()?, r.bit()?));
    }
    if more_layers > 0 {
        r.bits(2 * (8 - more_layers))?;
    }
    for (profile, level) in each {
        for _ in 0..(11 * profile + level) {
            r.bits(8)?;
        }
    }
    r.ue()?; // its own number
    let chroma = r.ue()?;
    if chroma > 3 {
        return None;
    }
    if chroma == 3 {
        r.bit()?;
    }
    let (width, height) = (r.ue()?, r.ue()?);
    let (mut across, mut down) = (0u32, 0u32);
    if r.bit()? == 1 {
        let (x, y) = match chroma {
            1 => (2, 2),
            2 => (2, 1),
            _ => (1, 1),
        };
        across = r.ue()?.checked_add(r.ue()?)?.checked_mul(x)?;
        down = r.ue()?.checked_add(r.ue()?)?.checked_mul(y)?;
    }
    let (luma_depth, chroma_depth) = (r.ue()?.min(7), r.ue()?.min(7));
    let side = |whole: u32, cut: u32| {
        let side = u16::try_from(whole.checked_sub(cut)?).ok()?;
        (side > 0 && u64::from(side) <= h264_sps::MAX_SIDE).then_some(side)
    };
    let details = HevcDetails {
        profile,
        layers: more_layers + 1,
        nested,
        chroma,
        luma_depth,
        chroma_depth,
    };
    Some((side(width, across)?, side(height, down)?, details))
}

/// One picture or packet of sound in the file.
struct Sample {
    at: u64,
    size: u32,
}

struct Picture {
    sample: Sample,
    /// When it is shown, in [`VIDEO_SCALE`] from the file's start.
    shown: u64,
    key: bool,
}

/// An MP4 being written: what comes goes to the file at once, and the list
/// of it, which a player starts from, at the end.
pub struct Mp4<W: Write + Seek> {
    out: W,
    /// The bytes written.
    at: u64,
    shape: Shape,
    /// The header of the pictures' track.
    entry: Vec<u8>,
    started: Instant,
    pictures: Vec<Picture>,
    sound: Vec<Sample>,
    /// The last packet of sound's number.
    heard: Option<u64>,
    /// The least that sound was before its picture, over how many packets.
    early: (u64, u32),
}

/// Where the recorded data's box starts, after the file's kind.
const DATA_AT: u64 = 28;

impl<W: Write + Seek> Mp4<W> {
    /// Start a file with the keyframe `unit`, shown at `now`. `None` when it
    /// holds no parameter sets that read.
    pub fn start(mut out: W, unit: &[u8], now: Instant) -> io::Result<Option<Self>> {
        let Some(sets) = sets(unit) else {
            return Ok(None);
        };
        let entry = video_entry(&sets);
        let mut head = boxed(b"ftyp", |b| {
            b.extend(b"isom");
            b.extend(0x200u32.to_be_bytes());
            b.extend(b"isomiso2mp41");
        });
        debug_assert_eq!(head.len() as u64, DATA_AT);
        // Its length in the long form: a long recording is past 4 GB.
        head.extend(1u32.to_be_bytes());
        head.extend(b"mdat");
        head.extend([0; 8]);
        out.write_all(&head)?;
        let mut file = Self {
            out,
            at: head.len() as u64,
            shape: sets.shape,
            entry,
            started: now,
            pictures: Vec::new(),
            sound: Vec::new(),
            heard: None,
            early: (u64::MAX, 0),
        };
        file.picture(unit, true, now)?;
        Ok(Some(file))
    }

    /// Whether the keyframe `unit` is read as this file's header says. One
    /// with no parameter sets goes by those before it.
    fn holds(&self, unit: &[u8]) -> bool {
        sets(unit).is_none_or(|sets| video_entry(&sets) == self.entry)
    }

    /// The bytes in the file so far.
    pub fn bytes(&self) -> u64 {
        self.at
    }

    /// Add the picture `unit` (Annex B), shown at `now`.
    pub fn picture(&mut self, unit: &[u8], key: bool, now: Instant) -> io::Result<()> {
        // Each part after its length, in place of a start code.
        let mut parts = Vec::with_capacity(unit.len() + 16);
        for nal in nal_units(unit) {
            parts.extend((nal.len() as u32).to_be_bytes());
            parts.extend(nal);
        }
        if parts.is_empty() {
            return Ok(());
        }
        let shown = self.units(now, VIDEO_SCALE);
        let after = self.pictures.last().map_or(0, |last| last.shown + 1);
        let sample = self.write(&parts)?;
        self.pictures.push(Picture {
            sample,
            shown: shown.max(after),
            key,
        });
        Ok(())
    }

    /// Add the packet of sound `packet`, the computer's `number`th, heard at
    /// `now`. One out of its turn is left out.
    pub fn sound(&mut self, number: u64, packet: &[u8], now: Instant) -> io::Result<()> {
        let next = self.sound.len() as u64;
        let due = self.units(now, SOUND_SCALE) / PACKET;
        let mut place = match self.heard {
            Some(heard) if number <= heard && heard - number < 100 => return Ok(()),
            Some(heard) if number > heard && number - heard < 100 => next + (number - heard - 1),
            // The first, or one of a new connection's count.
            _ => next.max(due),
        };
        self.heard = Some(number);
        if place > due + LATE {
            self.early = (u64::MAX, 0);
            return Ok(());
        }
        let before = due.saturating_sub(place);
        self.early = (self.early.0.min(before), self.early.1 + 1);
        if before > OFF {
            place = due;
        } else if self.early.1 >= LOOK {
            place += self.early.0;
        }
        if before > OFF || self.early.1 >= LOOK {
            self.early = (u64::MAX, 0);
        }
        for _ in next..place {
            let silence = self.write(SILENCE)?;
            self.sound.push(silence);
        }
        let sample = self.write(packet)?;
        self.sound.push(sample);
        Ok(())
    }

    /// Finish the file, its last picture shown until `now`.
    pub fn finish(mut self, now: Instant, unix: u64) -> io::Result<W> {
        let last = self.pictures.last().map_or(0, |p| p.shown);
        let until = self.units(now, VIDEO_SCALE).max(last + VIDEO_SCALE / 30);
        let index = self.index(until, unix);
        self.out.write_all(&index)?;
        self.out.seek(SeekFrom::Start(DATA_AT + 8))?;
        let length = self.at - DATA_AT;
        self.out.write_all(&length.to_be_bytes())?;
        self.out.flush()?;
        Ok(self.out)
    }

    fn units(&self, now: Instant, scale: u64) -> u64 {
        let past = now.saturating_duration_since(self.started);
        (past.as_micros() * u128::from(scale) / 1_000_000) as u64
    }

    fn write(&mut self, data: &[u8]) -> io::Result<Sample> {
        self.out.write_all(data)?;
        let at = self.at;
        self.at += data.len() as u64;
        Ok(Sample {
            at,
            size: data.len() as u32,
        })
    }

    /// The list of what is in the file (`moov`).
    fn index(&self, until: u64, unix: u64) -> Vec<u8> {
        // Seconds since 1904, as the format counts.
        let made = unix + 2_082_844_800;
        let heard = self.sound.len() as u64 * PACKET;
        let millis = (until * 1000 / VIDEO_SCALE).max(heard * 1000 / SOUND_SCALE);
        let mut lasts: Vec<u32> = Vec::with_capacity(self.pictures.len());
        for (at, picture) in self.pictures.iter().enumerate() {
            let next = self.pictures.get(at + 1).map_or(until, |p| p.shown);
            lasts.push(next.saturating_sub(picture.shown).min(u64::from(u32::MAX)) as u32);
        }
        let keys: Vec<u32> = (1..)
            .zip(&self.pictures)
            .filter(|(_, picture)| picture.key)
            .map(|(number, _)| number)
            .collect();
        boxed(b"moov", |b| {
            b.extend(full(b"mvhd", 1, 0, |b| {
                times(b, made, 1000, millis);
                b.extend(0x0001_0000u32.to_be_bytes()); // as fast as it was
                b.extend(0x0100u16.to_be_bytes()); // as loud
                b.extend([0; 10]);
                matrix(b);
                b.extend([0; 24]);
                b.extend(3u32.to_be_bytes()); // the next track's number
            }));
            let samples: Vec<&Sample> = self.pictures.iter().map(|p| &p.sample).collect();
            b.extend(track(&Track {
                number: 1,
                made,
                millis: until * 1000 / VIDEO_SCALE,
                size: Some((self.shape.width, self.shape.height)),
                scale: VIDEO_SCALE,
                length: until,
                entry: &self.entry,
                lasts: &lasts,
                keys: Some(&keys),
                samples: &samples,
            }));
            if !self.sound.is_empty() {
                let samples: Vec<&Sample> = self.sound.iter().collect();
                b.extend(track(&Track {
                    number: 2,
                    made,
                    millis: heard * 1000 / SOUND_SCALE,
                    size: None,
                    scale: SOUND_SCALE,
                    length: heard,
                    entry: &sound_entry(),
                    lasts: &vec![PACKET as u32; samples.len()],
                    keys: None,
                    samples: &samples,
                }));
            }
        })
    }
}

/// A box: its length, its kind, and what `fill` puts in it.
fn boxed(kind: &[u8; 4], fill: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let mut b = vec![0; 4];
    b.extend(kind);
    fill(&mut b);
    let length = b.len() as u32;
    b[..4].copy_from_slice(&length.to_be_bytes());
    b
}

/// A box with a version and flags.
fn full(kind: &[u8; 4], version: u8, flags: u32, fill: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    boxed(kind, |b| {
        b.extend(((u32::from(version) << 24) | flags).to_be_bytes());
        fill(b);
    })
}

fn times(b: &mut Vec<u8>, made: u64, scale: u32, length: u64) {
    b.extend(made.to_be_bytes());
    b.extend(made.to_be_bytes());
    b.extend(scale.to_be_bytes());
    b.extend(length.to_be_bytes());
}

/// Neither turned nor stretched.
fn matrix(b: &mut Vec<u8>) {
    for value in [0x0001_0000u32, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000] {
        b.extend(value.to_be_bytes());
    }
}

struct Track<'a> {
    number: u32,
    made: u64,
    millis: u64,
    /// The pictures' size; none for sound.
    size: Option<(u16, u16)>,
    scale: u64,
    length: u64,
    entry: &'a [u8],
    /// How long each sample lasts.
    lasts: &'a [u32],
    /// The numbers of those a player can start at; none when at any.
    keys: Option<&'a [u32]>,
    samples: &'a [&'a Sample],
}

fn track(t: &Track<'_>) -> Vec<u8> {
    boxed(b"trak", |b| {
        b.extend(full(b"tkhd", 1, 3, |b| {
            b.extend(t.made.to_be_bytes());
            b.extend(t.made.to_be_bytes());
            b.extend(t.number.to_be_bytes());
            b.extend([0; 4]);
            b.extend(t.millis.to_be_bytes());
            b.extend([0; 12]);
            let loud: u16 = if t.size.is_some() { 0 } else { 0x0100 };
            b.extend(loud.to_be_bytes());
            b.extend([0; 2]);
            matrix(b);
            let (width, height) = t.size.unwrap_or((0, 0));
            b.extend((u32::from(width) << 16).to_be_bytes());
            b.extend((u32::from(height) << 16).to_be_bytes());
        }));
        b.extend(boxed(b"mdia", |b| {
            b.extend(full(b"mdhd", 1, 0, |b| {
                times(b, t.made, t.scale as u32, t.length);
                b.extend(0x55c4u16.to_be_bytes()); // no language
                b.extend([0; 2]);
            }));
            b.extend(full(b"hdlr", 0, 0, |b| {
                b.extend([0; 4]);
                b.extend(if t.size.is_some() { b"vide" } else { b"soun" });
                b.extend([0; 13]);
            }));
            b.extend(boxed(b"minf", |b| {
                b.extend(match t.size {
                    Some(_) => full(b"vmhd", 0, 1, |b| b.extend([0; 8])),
                    None => full(b"smhd", 0, 0, |b| b.extend([0; 4])),
                });
                b.extend(boxed(b"dinf", |b| {
                    b.extend(full(b"dref", 0, 0, |b| {
                        b.extend(1u32.to_be_bytes());
                        b.extend(full(b"url ", 0, 1, |_| {})); // in this file
                    }));
                }));
                b.extend(boxed(b"stbl", |b| tables(b, t)));
            }));
        }));
    })
}

/// Where each sample is, how large, and how long it lasts.
fn tables(b: &mut Vec<u8>, t: &Track<'_>) {
    let count = t.samples.len() as u32;
    b.extend(full(b"stsd", 0, 0, |b| {
        b.extend(1u32.to_be_bytes());
        b.extend(t.entry);
    }));
    b.extend(full(b"stts", 0, 0, |b| {
        let runs: Vec<&[u32]> = t.lasts.chunk_by(|a, b| a == b).collect();
        b.extend((runs.len() as u32).to_be_bytes());
        for run in runs {
            b.extend((run.len() as u32).to_be_bytes());
            b.extend(run[0].to_be_bytes());
        }
    }));
    if let Some(keys) = t.keys {
        b.extend(full(b"stss", 0, 0, |b| {
            b.extend((keys.len() as u32).to_be_bytes());
            keys.iter().for_each(|key| b.extend(key.to_be_bytes()));
        }));
    }
    // Each on its own, since sound and pictures take turns.
    b.extend(full(b"stsc", 0, 0, |b| {
        for value in [1u32, 1, 1, 1] {
            b.extend(value.to_be_bytes());
        }
    }));
    b.extend(full(b"stsz", 0, 0, |b| {
        b.extend(0u32.to_be_bytes());
        b.extend(count.to_be_bytes());
        t.samples
            .iter()
            .for_each(|s| b.extend(s.size.to_be_bytes()));
    }));
    b.extend(full(b"co64", 0, 0, |b| {
        b.extend(count.to_be_bytes());
        t.samples.iter().for_each(|s| b.extend(s.at.to_be_bytes()));
    }));
}

/// The pictures' codec, with the parameter sets a player starts it by.
fn video_entry(sets: &Sets<'_>) -> Vec<u8> {
    let set = |b: &mut Vec<u8>, set: &[u8]| {
        b.extend((set.len() as u16).to_be_bytes());
        b.extend(set);
    };
    let (kind, how) = match sets.shape.codec {
        Codec::H264 => (
            b"avc1",
            boxed(b"avcC", |b| {
                b.push(1);
                b.extend(&sets.sps[1..3]);
                b.push(sets.sps.get(3).copied().unwrap_or(0));
                b.extend([0xff, 0xe1]); // lengths of four bytes; one SPS
                set(b, sets.sps);
                b.push(1);
                set(b, sets.pps);
                // The profiles from High on say these too.
                if let Some((chroma, luma_depth, chroma_depth)) = high_details(sets.sps) {
                    b.extend([0xfc | chroma, 0xf8 | luma_depth, 0xf8 | chroma_depth, 0]);
                }
            }),
        ),
        Codec::H265 => (b"hvc1", hevc_config(sets, set)),
    };
    boxed(kind, |b| {
        b.extend([0; 6]);
        b.extend(1u16.to_be_bytes());
        b.extend([0; 16]);
        b.extend(sets.shape.width.to_be_bytes());
        b.extend(sets.shape.height.to_be_bytes());
        b.extend(0x0048_0000u32.to_be_bytes()); // 72 dots an inch
        b.extend(0x0048_0000u32.to_be_bytes());
        b.extend([0; 4]);
        b.extend(1u16.to_be_bytes());
        b.extend([0; 32]);
        b.extend(0x18u16.to_be_bytes());
        b.extend(0xffffu16.to_be_bytes());
        b.extend(how);
    })
}

fn hevc_config(sets: &Sets<'_>, set: impl Fn(&mut Vec<u8>, &[u8])) -> Vec<u8> {
    boxed(b"hvcC", |b| {
        // Read before, for the size.
        let Some((_, _, says)) = hevc_shape(sets.sps) else {
            return;
        };
        b.push(1);
        b.extend(says.profile);
        b.extend([0xf0, 0, 0xfc]);
        b.push(0xfc | says.chroma as u8);
        b.push(0xf8 | says.luma_depth as u8);
        b.push(0xf8 | says.chroma_depth as u8);
        b.extend([0; 2]);
        b.push(((says.layers as u8) << 3) | ((says.nested as u8) << 2) | 3);
        b.push(3);
        for (kind, one) in [(32, sets.vps), (33, sets.sps), (34, sets.pps)] {
            b.push(0x80 | kind);
            b.extend(1u16.to_be_bytes());
            set(b, one);
        }
    })
}

/// Opus, 48 kHz stereo, as every session's sound is.
fn sound_entry() -> Vec<u8> {
    boxed(b"Opus", |b| {
        b.extend([0; 6]);
        b.extend(1u16.to_be_bytes());
        b.extend([0; 8]);
        b.extend(2u16.to_be_bytes());
        b.extend(16u16.to_be_bytes());
        b.extend([0; 4]);
        b.extend(((SOUND_SCALE as u32) << 16).to_be_bytes());
        b.extend(boxed(b"dOps", |b| {
            b.extend([0, 2]);
            b.extend(312u16.to_be_bytes()); // what its encoder looks ahead
            b.extend((SOUND_SCALE as u32).to_be_bytes());
            b.extend([0, 0, 0]);
        }));
    })
}

/// Something of a session to record, with when it came.
pub enum Piece {
    Picture {
        unit: Vec<u8>,
        key: bool,
        came: Instant,
    },
    Sound {
        number: u64,
        packet: Vec<u8>,
        came: Instant,
    },
}

impl Piece {
    pub fn size(&self) -> usize {
        match self {
            Self::Picture { unit, .. } => unit.len(),
            Self::Sound { packet, .. } => packet.len(),
        }
    }
}

/// The most kept while no file is there for it.
const MOST_HELD: usize = 64 << 20;

/// A session's recording: one file after another, each asked for when it is
/// needed and given with [`give`](Self::give).
pub struct Recording<W: Write + Seek> {
    file: Option<Mp4<W>>,
    /// What waits for a file, from a keyframe on.
    held: Vec<Piece>,
    held_bytes: usize,
    /// A file that came with nothing to go in it yet.
    spare: Option<W>,
    /// The files done, and the time in them.
    done: u32,
    recorded: Duration,
}

impl<W: Write + Seek> Default for Recording<W> {
    fn default() -> Self {
        Self {
            file: None,
            held: Vec::new(),
            held_bytes: 0,
            spare: None,
            done: 0,
            recorded: Duration::ZERO,
        }
    }
}

impl<W: Write + Seek> Recording<W> {
    /// Whether it waits for a file.
    pub fn wants(&self) -> bool {
        self.file.is_none() && !self.held.is_empty()
    }

    /// The files that are whole.
    pub fn done(&self) -> u32 {
        self.done
    }

    pub fn bytes(&self) -> u64 {
        self.file.as_ref().map_or(0, Mp4::bytes)
    }

    /// The time recorded, up to `now`.
    pub fn lasts(&self, now: Instant) -> Duration {
        let open = self.file.as_ref().map(|f| f.started);
        let since = open.or(self.held.first().map(|p| match p {
            Piece::Picture { came, .. } | Piece::Sound { came, .. } => *came,
        }));
        self.recorded + since.map_or(Duration::ZERO, |s| now.saturating_duration_since(s))
    }

    /// Record `piece`. One before the first keyframe has nothing to follow.
    pub fn add(&mut self, piece: Piece, unix: u64) -> io::Result<()> {
        if let Piece::Picture {
            unit,
            key: true,
            came,
        } = &piece
        {
            if self.file.as_ref().is_some_and(|f| !f.holds(unit)) {
                self.close(*came, unix)?;
            }
            if self.file.is_none() && sets(unit).is_none() {
                return Ok(());
            }
        }
        if self.file.is_some() {
            return self.put(piece);
        }
        let key = matches!(piece, Piece::Picture { key: true, .. });
        if self.held.is_empty() && !key {
            return Ok(());
        }
        self.held_bytes += piece.size();
        if self.held_bytes > MOST_HELD {
            self.held.clear();
            self.held_bytes = 0;
            if !key {
                return Ok(());
            }
            self.held_bytes = piece.size();
        }
        self.held.push(piece);
        match self.spare.take() {
            Some(out) => self.give(out, unix),
            None => Ok(()),
        }
    }

    /// The file it waits for.
    pub fn give(&mut self, out: W, unix: u64) -> io::Result<()> {
        if self.held.is_empty() {
            self.spare = Some(out);
            return Ok(());
        }
        let mut held = std::mem::take(&mut self.held).into_iter();
        self.held_bytes = 0;
        if let Some(Piece::Picture { unit, came, .. }) = held.next() {
            self.file = Mp4::start(out, &unit, came)?;
        }
        // One that needs a file of its own among them asks for the next.
        for piece in held {
            self.add(piece, unix)?;
        }
        Ok(())
    }

    fn put(&mut self, piece: Piece) -> io::Result<()> {
        let Some(file) = &mut self.file else {
            return Ok(());
        };
        match piece {
            Piece::Picture { unit, key, came } => file.picture(&unit, key, came),
            Piece::Sound {
                number,
                packet,
                came,
            } => file.sound(number, &packet, came),
        }
    }

    /// Finish the file there is, at `now`.
    pub fn close(&mut self, now: Instant, unix: u64) -> io::Result<()> {
        if let Some(file) = self.file.take() {
            self.recorded += now.saturating_duration_since(file.started);
            file.finish(now, unix)?;
            self.done += 1;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    const AVC: [&str; 2] = [
        "67640020acd94056061e6f011000000300100000030140f1831960",
        "68ebe3cb22c0",
    ];
    const HEVC: [&str; 3] = [
        "40010c01ffff0408000003009e08000003000078959809",
        "4201010408000003009e08000003000078900055900603bf2cacd24995e02dc08080010000030001000003000108",
        "4401c172860c4624",
    ];

    fn hex(text: &str) -> Vec<u8> {
        (0..text.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
            .collect()
    }

    fn unit(nals: &[Vec<u8>]) -> Vec<u8> {
        nals.iter()
            .flat_map(|nal| [vec![0, 0, 0, 1], nal.clone()].concat())
            .collect()
    }

    fn key(sets: &[&str], slice: u8) -> Vec<u8> {
        let mut nals: Vec<Vec<u8>> = sets.iter().map(|s| hex(s)).collect();
        nals.push(vec![slice, 1, 2, 3]);
        unit(&nals)
    }

    /// What is in the box at the end of `path`, the first of each name.
    fn within<'a>(mut data: &'a [u8], path: &[(&str, usize)]) -> &'a [u8] {
        for (name, skip) in path {
            data = loop {
                let mut size = u32::from_be_bytes(data[..4].try_into().unwrap()) as usize;
                let mut head = 8;
                if size == 1 {
                    size = u64::from_be_bytes(data[8..16].try_into().unwrap()) as usize;
                    head = 16;
                }
                if &data[4..8] == name.as_bytes() {
                    break &data[head + skip..size];
                }
                data = &data[size..];
            };
        }
        data
    }

    fn number(data: &[u8], at: usize) -> u32 {
        u32::from_be_bytes(data[at..at + 4].try_into().unwrap())
    }

    const STBL: [(&str, usize); 5] = [
        ("moov", 0),
        ("trak", 0),
        ("mdia", 0),
        ("minf", 0),
        ("stbl", 0),
    ];

    fn table<'a>(file: &'a [u8], sound: bool, name: &str) -> &'a [u8] {
        let moov = within(file, &STBL[..1]);
        let track = within(moov, &STBL[1..2]);
        let rest = if sound {
            // The track after the pictures'.
            let at = track.as_ptr() as usize - moov.as_ptr() as usize + track.len();
            &moov[at..]
        } else {
            moov
        };
        within(within(rest, &STBL[1..]), &[(name, 4)])
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn a_keyframe_says_what_the_pictures_are() {
        let shape = |unit: &[u8]| sets(unit).map(|s| s.shape);
        let size = (1366, 768);
        for (codec, unit) in [
            (Codec::H264, key(&AVC, 0x65)),
            (Codec::H265, key(&HEVC, 0x26)),
        ] {
            let (width, height) = size;
            assert_eq!(
                shape(&unit),
                Some(Shape {
                    codec,
                    width,
                    height
                })
            );
            // Cut short, it says nothing or the same: never something else.
            for end in 0..unit.len() {
                let said = shape(&unit[..end]);
                assert!(said.is_none_or(|s| (s.width, s.height) == size), "{end}");
            }
        }
        assert_eq!(shape(&unit(&[vec![0x65, 1, 2, 3]])), None);
    }

    #[test]
    fn a_file_lists_what_it_was_given() {
        let t = Instant::now();
        let first = key(&AVC, 0x65);
        let mut file = Mp4::start(Cursor::new(Vec::new()), &first, t)
            .unwrap()
            .unwrap();
        // Before the sound there is silence, and its gaps are filled.
        for (number, at) in [(7, 400), (8, 420), (8, 420), (10, 460)] {
            file.sound(number, &[0xfc, 9, 9], t + ms(at)).unwrap();
        }
        let delta = unit(&[vec![0x41, 5, 6]]);
        file.picture(&delta, false, t + ms(100)).unwrap();
        // Two that came at once are one after the other all the same.
        file.picture(&delta, false, t + ms(100)).unwrap();
        file.picture(&first, true, t + ms(600)).unwrap();
        let out = file.finish(t + ms(1000), 0).unwrap().into_inner();

        assert_eq!(&out[4..8], b"ftyp");
        let lasts = table(&out, false, "stts");
        let runs: Vec<_> = (0..number(lasts, 0) as usize)
            .map(|i| (number(lasts, 4 + i * 8), number(lasts, 8 + i * 8)))
            .collect();
        assert_eq!(runs, [(1, 9000), (1, 1), (1, 44_999), (1, 36_000)]);
        let keys = table(&out, false, "stss");
        assert_eq!(
            (number(keys, 0), number(keys, 4), number(keys, 8)),
            (2, 1, 4)
        );
        // Each picture is where the list says, its parts after their lengths.
        let (sizes, places) = (table(&out, false, "stsz"), table(&out, false, "co64"));
        let (at, size) = (number(places, 16) as usize, number(sizes, 12) as usize);
        assert_eq!(out[at..at + size], [0, 0, 0, 3, 0x41, 5, 6]);
        let sizes = table(&out, true, "stsz");
        let count = number(sizes, 4) as usize;
        let heard: Vec<_> = (0..count)
            .map(|i| out[number(table(&out, true, "co64"), 8 + i * 8) as usize + 1])
            .collect();
        assert_eq!(count, 24, "20 packets are 400 ms");
        assert_eq!(heard[19..], [0xff, 9, 9, 0xff, 9]);
        assert_eq!(table(&out, false, "stsd")[8..12], *b"avc1");
        assert_eq!(table(&out, true, "stsd")[8..12], *b"Opus");
        within(&out, &[("mdat", 0)]);
    }

    #[test]
    fn sound_that_waited_does_not_run_behind_its_picture() {
        let t = Instant::now();
        let unit = key(&HEVC, 0x26);
        let mut file = Mp4::start(Cursor::new(Vec::new()), &unit, t)
            .unwrap()
            .unwrap();
        for n in 0..10 {
            file.sound(n, &[1], t + ms(n * 20)).unwrap();
        }
        // A second went by, and then what was said in it came at once.
        for n in 10..60 {
            file.sound(n, &[1], t + ms(1200)).unwrap();
        }
        assert_eq!(file.sound.len() as u64, 61 + LATE);
        for n in 60..120 {
            file.sound(n, &[1], t + ms(n * 20)).unwrap();
        }
        let late = file.sound.len() as i64 - 120;
        assert!((0..=LATE as i64).contains(&late), "{late}");
    }

    #[test]
    fn sound_keeps_to_its_picture_from_the_first_packet_on() {
        let t = Instant::now();
        let start = || {
            Mp4::start(Cursor::new(Vec::new()), &key(&AVC, 0x65), t)
                .unwrap()
                .unwrap()
        };
        let mut file = start();
        file.sound(5, &[1], t + ms(180)).unwrap();
        assert_eq!(file.sound.len(), 10, "it was heard at 180 ms");
        // Three at a time, as a network brings them: none is lost or moved.
        for n in 6..306u64 {
            let came = 180 + (n - 5).div_ceil(3) * 60;
            file.sound(n, &[1], t + ms(came)).unwrap();
        }
        assert_eq!(file.sound.len(), 310);
        // A new connection counts from the start again.
        file.sound(0, &[1], t + ms(7000)).unwrap();
        assert_eq!(file.sound.len(), 351);

        // A computer whose clock is a hundredth slower, and one faster.
        for each in [20_200, 19_800] {
            let mut file = start();
            for n in 0..3000u64 {
                let came = Duration::from_micros(n * each);
                file.sound(n, &[1], t + came).unwrap();
                let due = came.as_millis() as i64 / 20 + 1;
                let off = file.sound.len() as i64 - due;
                assert!((-3..=LATE as i64).contains(&off), "{each} {n}: {off}");
            }
        }
    }

    #[test]
    fn a_recording_starts_at_a_keyframe_and_takes_a_file_for_each_size() {
        let t = Instant::now();
        let picture = |unit: Vec<u8>, key, at| Piece::Picture {
            unit,
            key,
            came: t + ms(at),
        };
        let delta = || unit(&[vec![0x41, 5, 6]]);
        let mut all = Recording::<Cursor<Vec<u8>>>::default();
        all.add(picture(delta(), false, 0), 0).unwrap();
        assert!(!all.wants(), "nothing to follow yet");
        let mut early = Recording::default();
        early.give(Cursor::new(Vec::new()), 0).unwrap();
        early.add(picture(key(&AVC, 0x65), true, 0), 0).unwrap();
        assert!(!early.wants() && early.file.is_some(), "it had come before");
        all.add(picture(key(&AVC, 0x65), true, 100), 0).unwrap();
        all.add(picture(delta(), false, 200), 0).unwrap();
        assert!(all.wants());
        all.give(Cursor::new(Vec::new()), 0).unwrap();
        assert!(!all.wants());
        assert_eq!(all.file.as_ref().unwrap().pictures.len(), 2);
        // Another codec, as a session that starts over may have.
        all.add(picture(key(&HEVC, 0x26), true, 300), 0).unwrap();
        assert!(all.wants());
        assert_eq!(all.done(), 1);
        assert_eq!(all.lasts(t + ms(500)), ms(400));
        // It ends before there was a file for that.
        all.close(t + ms(500), 0).unwrap();
        assert_eq!(all.done(), 1);
    }

    #[test]
    fn an_encoder_that_says_something_else_gets_a_file_of_its_own() {
        let t = Instant::now();
        let mut all = Recording::<Cursor<Vec<u8>>>::default();
        let mut keyframe = |sets: &[&str], at| {
            let (unit, came) = (key(sets, 0x65), t + ms(at));
            let piece = Piece::Picture {
                unit,
                key: true,
                came,
            };
            all.add(piece, 0).unwrap();
            if all.wants() {
                all.give(Cursor::new(Vec::new()), 0).unwrap();
            }
            all.done()
        };
        assert_eq!(keyframe(&AVC, 0), 0);
        assert_eq!(keyframe(&AVC, 100), 0, "the same again");
        assert_eq!(keyframe(&[], 200), 0, "it goes by those before");
        assert_eq!(keyframe(&[AVC[0], "68ebe3cb22d0"], 300), 1);
        assert_eq!(high_details(&hex(AVC[0])), Some((1, 0, 0)));
    }

    /// Real streams, and ffmpeg's word on what became of them.
    #[test]
    fn a_player_reads_the_file() {
        use std::process::Command;
        let dir = std::env::temp_dir().join(format!("pocketdesk-rec-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let run = |program: &str, args: &str| {
            let out = Command::new(program)
                .args(args.split(' '))
                .current_dir(&dir)
                .output();
            out.ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&[o.stdout, o.stderr].concat()).into_owned())
        };
        for (coder, name) in [("libx264", "h264"), ("libx265", "hevc")] {
            let params = coder.replace("lib", "-") + "-params";
            let made = format!(
                "-v error -y -f lavfi -i testsrc=size=322x182:rate=10 -t 2 -c:v {coder} \
                 -tune zerolatency {params} aud=1:keyint=10:repeat-headers=1:log-level=none \
                 -pix_fmt yuv420p -f {name} in"
            );
            let made = made.replace("  ", " ");
            if run("ffmpeg", &made).is_none() {
                eprintln!("no ffmpeg with {coder} here: skipped");
                continue;
            }
            let data = std::fs::read(dir.join("in")).unwrap();
            let aud: &[u8] = if name == "h264" {
                &[0, 0, 0, 1, 9]
            } else {
                &[0, 0, 0, 1, 0x46, 1]
            };
            let mut starts: Vec<usize> = data
                .windows(aud.len())
                .enumerate()
                .filter(|(_, w)| *w == aud)
                .map(|(at, _)| at)
                .collect();
            starts.push(data.len());
            assert_eq!(starts.len(), 21);
            let t = Instant::now();
            let mut all = Recording::default();
            for (n, unit) in starts.windows(2).enumerate() {
                let came = t + ms(n as u64 * 100);
                let unit = data[unit[0]..unit[1]].to_vec();
                all.add(
                    Piece::Picture {
                        unit,
                        key: n % 10 == 0,
                        came,
                    },
                    0,
                )
                .unwrap();
                if all.wants() {
                    let file = std::fs::File::create(dir.join("out.mp4")).unwrap();
                    all.give(file, 0).unwrap();
                }
                for number in n as u64 * 5..(n as u64 + 1) * 5 {
                    let packet = SILENCE.to_vec();
                    let came = t + ms(number * 20);
                    all.add(
                        Piece::Sound {
                            number,
                            packet,
                            came,
                        },
                        0,
                    )
                    .unwrap();
                }
            }
            all.close(t + ms(2000), 0).unwrap();
            let said = run("ffmpeg", "-v warning -i out.mp4 -f null -").unwrap();
            assert_eq!(said, "", "{name}");
            let probe = "-v error -count_frames -show_entries \
                         stream=codec_name,width,height,nb_read_frames,duration -of csv=p=0 out.mp4";
            let probe = probe.split_whitespace().collect::<Vec<_>>().join(" ");
            let said = run("ffprobe", &probe).unwrap();
            let lines: Vec<&str> = said.lines().collect();
            assert_eq!(lines[0], format!("{name},322,182,2.000000,20"), "{said}");
            assert!(
                lines[1].starts_with("opus,") && lines[1].contains(",100"),
                "{said}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
