//! What the server and the camera's media source agree on: the class the
//! installer registers, and the pipe the pictures go through. Both compile
//! this file (`server/src/phone_camera/windows.rs` the other).

/// The media source's class, as the installer registers it
/// (`packaging/windows/pocketdesk.iss`) and `MFCreateVirtualCamera` takes it.
pub const CLSID: &str = "{A37F980D-BE6E-4863-8D7D-4CBE94F24B9D}";

/// [`CLSID`] as a number, as code compares it.
pub const CLASS: u128 = 0xA37F980D_BE6E_4863_8D7D_4CBE94F24B9D;

/// The pipe the server writes pictures to.
pub const PIPE: &str = r"\\.\pipe\pocketdesk-camera";

/// How long [`hello`] is.
pub const HELLO: usize = 8;

const MAGIC: [u8; 4] = *b"PDC1";

/// The longest side a picture on the pipe may have.
const MAX_SIDE: usize = 1936;

/// What the server says first to who opens the pipe: that it is one, and
/// the size of every picture that follows.
pub fn hello(width: usize, height: usize) -> Option<[u8; HELLO]> {
    let fits = |side: usize| (16..=MAX_SIDE).contains(&side) && side.is_multiple_of(2);
    if !fits(width) || !fits(height) {
        return None;
    }
    let mut said = [0; HELLO];
    said[..4].copy_from_slice(&MAGIC);
    said[4..6].copy_from_slice(&(width as u16).to_le_bytes());
    said[6..].copy_from_slice(&(height as u16).to_le_bytes());
    Some(said)
}

/// The size [`hello`] says; `None` when it is not one.
pub fn read_hello(said: &[u8; HELLO]) -> Option<(usize, usize)> {
    let side = |at: usize| usize::from(u16::from_le_bytes([said[at], said[at + 1]]));
    let (width, height) = (side(4), side(6));
    (hello(width, height)? == *said).then_some((width, height))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_class_is_one_in_both_ways() {
        let digits: String = CLSID.chars().filter(char::is_ascii_hexdigit).collect();
        assert_eq!(u128::from_str_radix(&digits, 16), Ok(CLASS));
    }

    #[test]
    fn a_hello_says_the_size_and_nothing_else_is_one() {
        for size in [(1280, 720), (720, 1280), (1920, 1088), (16, 16)] {
            assert_eq!(read_hello(&hello(size.0, size.1).unwrap()), Some(size));
        }
        for size in [(0, 720), (1281, 720), (1280, 14), (4096, 720)] {
            assert_eq!(hello(size.0, size.1), None, "{size:?}");
        }
        assert_eq!(read_hello(b"PDC2\0\x05\xd0\x02"), None);
        assert_eq!(read_hello(b"PDC1\xff\xff\xff\xff"), None);
    }
}
