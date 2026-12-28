//! What the server and the camera's media source agree on: the class the
//! installer registers, how a camera is told where its pictures are, and the
//! pipe they go through. Both compile this file (`core/src/local/windows_camera.rs` the other).

/// The media source's class, as the installer registers it
/// (`packaging/windows/pocketdesk.iss`) and `MFCreateVirtualCamera` takes it.
pub const CLSID: &str = "{A37F980D-BE6E-4863-8D7D-4CBE94F24B9D}";

/// [`CLSID`] as a number, as code compares it.
pub const CLASS: u128 = 0xA37F980D_BE6E_4863_8D7D_4CBE94F24B9D;

/// The attribute the server sets on the camera it makes, its [`key`]; Windows
/// hands it to the media source of that camera and no other. Any account of
/// the PC can have Windows make a camera of this class: without the key it
/// shows nothing.
pub const KEY: u128 = 0x6B0F3D52_91C4_4E0B_A7D8_2F5E1C9B7A46;

/// What the name of each camera's pipe starts with; its own part follows.
const PIPES: &str = r"\\.\pipe\pocketdesk-camera-";

/// How long the own part of the pipe's name is.
const NAME: usize = 32;

/// How long the secret is that a reader says first. The pipe's name is not
/// one: pipes can be listed.
pub const SECRET: usize = 64;

/// A camera's key, of bytes nobody can guess: hex digits, as an attribute
/// carries them.
pub fn key(random: &[u8; (NAME + SECRET) / 2]) -> String {
    random.iter().map(|b| format!("{b:02x}")).collect()
}

/// Where one camera's pictures are, and what to say there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Door {
    pub pipe: String,
    pub secret: [u8; SECRET],
}

/// The door `key` opens; `None` when it is not one.
pub fn door(key: &str) -> Option<Door> {
    let plain = |b: &u8| matches!(b, b'0'..=b'9' | b'a'..=b'f');
    if key.len() != NAME + SECRET || !key.as_bytes().iter().all(plain) {
        return None;
    }
    let (name, secret) = key.split_at(NAME);
    Some(Door {
        pipe: format!("{PIPES}{name}"),
        secret: secret.as_bytes().try_into().ok()?,
    })
}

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
    fn a_key_opens_one_door_and_nothing_else_does() {
        let mut random = [7; (NAME + SECRET) / 2];
        random[NAME / 2..].fill(0xab);
        let key = key(&random);
        let door = door(&key).unwrap();
        assert_eq!(door.pipe, format!("{PIPES}{}", "07".repeat(NAME / 2)));
        assert_eq!(door.secret, b"ab".repeat(SECRET / 2)[..]);
        for other in [
            "",
            &key[1..],
            &key.to_uppercase(),
            &key.replacen("07", r"\.", 1),
            &format!("{key}0"),
        ] {
            assert_eq!(super::door(other), None, "{other}");
        }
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
