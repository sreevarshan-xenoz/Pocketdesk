//! The little of protocol buffers Quick Share's messages need: numbers and
//! bytes by their field, read without copying and never past the end.

/// A message being written.
#[derive(Default)]
pub struct Out(Vec<u8>);

impl Out {
    pub fn new() -> Self {
        Self::default()
    }

    fn put(&mut self, mut n: u64) {
        while n >= 0x80 {
            self.0.push(n as u8 | 0x80);
            n >>= 7;
        }
        self.0.push(n as u8);
    }

    pub fn int(mut self, field: u32, n: i64) -> Self {
        self.put(u64::from(field) << 3);
        // Negative ones too, as ten bytes: two's complement.
        self.put(n as u64);
        self
    }

    pub fn bytes(mut self, field: u32, bytes: &[u8]) -> Self {
        self.put(u64::from(field) << 3 | 2);
        self.put(bytes.len() as u64);
        self.0.extend_from_slice(bytes);
        self
    }

    pub fn message(self, field: u32, inner: Out) -> Self {
        self.bytes(field, &inner.0)
    }

    pub fn done(self) -> Vec<u8> {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Value<'a> {
    Int(u64),
    Bytes(&'a [u8]),
    Other,
}

/// A message read: known whole, its fields looked up as they are asked for.
#[derive(Debug, Clone, Copy)]
pub struct Message<'a>(&'a [u8]);

impl<'a> Message<'a> {
    /// `None` when it is not one: cut short, or of a kind no message here has.
    pub fn read(bytes: &'a [u8]) -> Option<Self> {
        let mut rest = bytes;
        while !rest.is_empty() {
            next(&mut rest)?;
        }
        Some(Self(bytes))
    }

    fn fields(self) -> impl Iterator<Item = (u32, Value<'a>)> {
        let mut rest = self.0;
        std::iter::from_fn(move || next(&mut rest))
    }

    /// A field's last value, as the format has it.
    pub fn int(self, field: u32) -> Option<i64> {
        self.fields()
            .filter_map(|(f, v)| match v {
                Value::Int(n) if f == field => Some(n as i64),
                _ => None,
            })
            .last()
    }

    /// Every value of a field.
    pub fn each(self, field: u32) -> impl Iterator<Item = &'a [u8]> {
        self.fields().filter_map(move |(f, v)| match v {
            Value::Bytes(bytes) if f == field => Some(bytes),
            _ => None,
        })
    }

    pub fn bytes(self, field: u32) -> Option<&'a [u8]> {
        self.each(field).last()
    }

    pub fn message(self, field: u32) -> Option<Message<'a>> {
        Message::read(self.bytes(field)?)
    }

    pub fn text(self, field: u32) -> Option<String> {
        self.bytes(field)
            .map(|b| String::from_utf8_lossy(b).into_owned())
    }
}

fn varint(rest: &mut &[u8]) -> Option<u64> {
    let mut n = 0u64;
    for shift in (0..64).step_by(7) {
        let (&byte, after) = rest.split_first()?;
        *rest = after;
        n |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(n);
        }
    }
    None
}

fn next<'a>(rest: &mut &'a [u8]) -> Option<(u32, Value<'a>)> {
    if rest.is_empty() {
        return None;
    }
    let key = varint(rest)?;
    let field = u32::try_from(key >> 3).ok().filter(|f| *f != 0)?;
    let mut take = |n: usize| {
        let (taken, after) = rest.split_at_checked(n)?;
        *rest = after;
        Some(taken)
    };
    let value = match key & 7 {
        0 => Value::Int(varint(rest)?),
        1 => take(8).map(|_| Value::Other)?,
        5 => take(4).map(|_| Value::Other)?,
        2 => {
            let len = usize::try_from(varint(rest)?).ok()?;
            let (taken, after) = rest.split_at_checked(len)?;
            *rest = after;
            Value::Bytes(taken)
        }
        _ => return None,
    };
    Some((field, value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_reads_back() {
        let bytes = Out::new()
            .int(1, 150)
            .int(2, -1)
            .message(3, Out::new().bytes(1, "Tamil த".as_bytes()))
            .bytes(4, b"a")
            .bytes(4, b"b")
            .done();
        // 150 is the format's own example.
        assert_eq!(bytes[..3], [0x08, 0x96, 0x01]);
        let m = Message::read(&bytes).unwrap();
        assert_eq!(m.int(1), Some(150));
        assert_eq!(m.int(2), Some(-1));
        assert_eq!(m.message(3).unwrap().text(1).unwrap(), "Tamil த");
        assert_eq!(m.each(4).collect::<Vec<_>>(), [b"a", b"b"]);
        assert_eq!(m.bytes(4), Some(&b"b"[..]));
        assert_eq!(m.int(9), None);
        assert_eq!(m.int(4), None, "bytes are no number");
    }

    #[test]
    fn a_message_cut_short_or_of_another_kind_is_none() {
        let bytes = Out::new().int(1, 300).bytes(2, b"hello").done();
        for end in 1..bytes.len() {
            let whole = end == 3;
            assert_eq!(Message::read(&bytes[..end]).is_some(), whole, "{end}");
        }
        // A length no buffer has, a number with no end, field 0, a group.
        assert!(Message::read(&[0x12, 0xff, 0xff, 0xff, 0xff, 0xff, 0x7f]).is_none());
        assert!(Message::read(&[0x08; 1]).is_none());
        assert!(Message::read(&[&[0x08][..], &[0xff; 12]].concat()).is_none());
        assert!(Message::read(&[0x00, 0x01]).is_none());
        assert!(Message::read(&[0x0b]).is_none());
        // Fixed-size ones are passed over.
        let m = [&[0x09][..], &[0; 8], &[0x15], &[0; 4], &[0x18, 7]].concat();
        assert_eq!(Message::read(&m).unwrap().int(3), Some(7));
    }
}
