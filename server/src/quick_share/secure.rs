//! Quick Share's encryption, from Google's public description of UKEY2 and
//! its securemessage: keys agreed with P-256, a number both screens show
//! (the only thing that tells the sender from somebody between), then every
//! message in AES-256-CBC under an HMAC of its own keys.

use aes::Aes256;
use aes::cipher::block_padding::Pkcs7;
use aes::cipher::{BlockDecryptMut, BlockEncryptMut, KeyIvInit};
use anyhow::{Context, Result, bail, ensure};
use ring::agreement::{self, ECDH_P256, EphemeralPrivateKey, UnparsedPublicKey};
use ring::rand::{SecureRandom, SystemRandom};
use ring::{digest, hmac};

use super::wire::{Message, Out};

const CLIENT_INIT: i64 = 2;
const SERVER_INIT: i64 = 3;
const CLIENT_FINISH: i64 = 4;
/// `P256_SHA512`, the one cipher both ends know.
const CIPHER: i64 = 100;
const NEXT_PROTOCOL: &[u8] = b"AES_256_CBC-HMAC_SHA256";
/// `GcmMetadata`'s type for a message between two devices.
const DEVICE_TO_DEVICE: i64 = 13;

pub fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| anyhow::anyhow!("no randomness"))?;
    Ok(bytes)
}

/// HKDF with SHA-256, one block long, as all of these keys are.
fn hkdf(secret: &[u8], salt: &[u8], info: &[u8]) -> [u8; 32] {
    let extracted = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, salt), secret);
    let key = hmac::Key::new(hmac::HMAC_SHA256, extracted.as_ref());
    let block = hmac::sign(&key, &[info, &[1]].concat());
    block.as_ref().try_into().expect("32 bytes")
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    let hash = digest::digest(&digest::SHA256, bytes);
    hash.as_ref().try_into().expect("32 bytes")
}

/// The number both screens show for these keys.
pub fn pin(auth: &[u8]) -> String {
    let (mut hash, mut by) = (0i32, 1i32);
    for byte in auth {
        hash = (hash + i32::from(*byte as i8) * by) % 9973;
        by = by * 31 % 9973;
    }
    format!("{:04}", hash.abs())
}

/// A public key as the messages carry it, from its uncompressed point.
fn wrap_key(point: &[u8]) -> Vec<u8> {
    let part = |bytes: &[u8]| {
        // Two's complement, big end first: a zero before the number.
        let from = bytes.iter().take_while(|b| **b == 0).count();
        [&[0], &bytes[from..]].concat()
    };
    let point = Out::new()
        .bytes(1, &part(&point[1..33]))
        .bytes(2, &part(&point[33..65]));
    Out::new().int(1, 1).message(2, point).done()
}

fn unwrap_key(bytes: &[u8]) -> Option<[u8; 65]> {
    let key = Message::read(bytes)?;
    if key.int(1)? != 1 {
        return None;
    }
    let key = key.message(2)?;
    let mut point = [0; 65];
    point[0] = 4;
    for (field, to) in [(1, 33), (2, 65)] {
        let part = key.bytes(field)?;
        let from = part.iter().take_while(|b| **b == 0).count();
        let part = &part[from..];
        if part.len() > 32 {
            return None;
        }
        point[to - part.len()..to].copy_from_slice(part);
    }
    Some(point)
}

fn wrap(kind: i64, inner: Out) -> Vec<u8> {
    Out::new().int(1, kind).message(2, inner).done()
}

fn unwrap(kind: i64, bytes: &[u8]) -> Result<Message<'_>> {
    let message = Message::read(bytes).context("not a handshake message")?;
    ensure!(message.int(1) == Some(kind), "another handshake message");
    message.message(2).context("an empty handshake message")
}

fn agree(mine: EphemeralPrivateKey, theirs: &[u8]) -> Result<[u8; 32]> {
    let theirs = unwrap_key(theirs).context("not a public key")?;
    agreement::agree_ephemeral(mine, &UnparsedPublicKey::new(&ECDH_P256, theirs), sha256)
        .map_err(|_| anyhow::anyhow!("not a usable public key"))
}

/// This computer's half of the handshake, its answer sent and the sender's
/// key still to come.
pub struct Handshake {
    mine: EphemeralPrivateKey,
    commitment: Vec<u8>,
    said: Vec<u8>,
}

impl Handshake {
    /// Answer the sender's first message: the answer, and what is left.
    pub fn answer(client_init: &[u8]) -> Result<(Vec<u8>, Self)> {
        let init = unwrap(CLIENT_INIT, client_init)?;
        ensure!(init.int(1) == Some(1), "another version of the handshake");
        ensure!(init.bytes(2).is_some_and(|r| r.len() == 32), "no random");
        ensure!(init.bytes(4) == Some(NEXT_PROTOCOL), "another protocol");
        let commitment = init
            .each(3)
            .filter_map(Message::read)
            .find(|c| c.int(1) == Some(CIPHER))
            .and_then(|c| c.bytes(2))
            .context("no cipher in common")?
            .to_vec();
        let (mine, key) = new_key()?;
        let answer = wrap(
            SERVER_INIT,
            Out::new()
                .int(1, 1)
                .bytes(2, &random::<32>()?)
                .int(3, CIPHER)
                .bytes(4, &key),
        );
        let said = [client_init, &answer].concat();
        Ok((
            answer,
            Self {
                mine,
                commitment,
                said,
            },
        ))
    }

    /// Take the sender's key, which must be the one it had settled on before
    /// it saw ours: the channel, and what the number is of.
    pub fn finish(self, client_finish: &[u8]) -> Result<(Channel, [u8; 32])> {
        let hash = digest::digest(&digest::SHA512, client_finish);
        ensure!(hash.as_ref() == self.commitment, "not the key it promised");
        let finish = unwrap(CLIENT_FINISH, client_finish)?;
        let secret = agree(self.mine, finish.bytes(1).context("no key")?)?;
        Ok(keys(&secret, &self.said, false))
    }
}

fn new_key() -> Result<(EphemeralPrivateKey, Vec<u8>)> {
    let mine = EphemeralPrivateKey::generate(&ECDH_P256, &SystemRandom::new())
        .map_err(|_| anyhow::anyhow!("no key"))?;
    let public = mine
        .compute_public_key()
        .map_err(|_| anyhow::anyhow!("no public key"))?;
    let key = wrap_key(public.as_ref());
    Ok((mine, key))
}

fn keys(secret: &[u8; 32], said: &[u8], client: bool) -> (Channel, [u8; 32]) {
    let auth = hkdf(secret, b"UKEY2 v1 auth", said);
    let next = hkdf(secret, b"UKEY2 v1 next", said);
    let d2d = sha256(b"D2D");
    let salt = sha256(b"SecureMessage");
    let way = |who: &[u8]| {
        let key = hkdf(&next, &d2d, who);
        Way {
            cipher: hkdf(&key, &salt, b"ENC:2"),
            mac: hmac::Key::new(hmac::HMAC_SHA256, &hkdf(&key, &salt, b"SIG:1")),
            count: 0,
        }
    };
    let (of_client, of_server) = (way(b"client"), way(b"server"));
    let (out, into) = if client {
        (of_client, of_server)
    } else {
        (of_server, of_client)
    };
    (Channel { out, into }, auth)
}

/// One direction's keys, and how many messages went it.
struct Way {
    cipher: [u8; 32],
    mac: hmac::Key,
    count: i32,
}

/// The encrypted channel, once the keys are agreed.
pub struct Channel {
    out: Way,
    into: Way,
}

impl Channel {
    pub fn seal(&mut self, message: &[u8]) -> Result<Vec<u8>> {
        self.out.count = self.out.count.checked_add(1).context("too many messages")?;
        let plain = Out::new()
            .bytes(1, message)
            .int(2, i64::from(self.out.count))
            .done();
        let iv = random::<16>()?;
        let body = cbc::Encryptor::<Aes256>::new(&self.out.cipher.into(), &iv.into())
            .encrypt_padded_vec_mut::<Pkcs7>(&plain);
        let header = Out::new()
            .int(1, 1)
            .int(2, 2)
            .bytes(5, &iv)
            .message(6, Out::new().int(1, DEVICE_TO_DEVICE).int(2, 1));
        let signed = Out::new().message(1, header).bytes(2, &body).done();
        let tag = hmac::sign(&self.out.mac, &signed);
        Ok(Out::new().bytes(1, &signed).bytes(2, tag.as_ref()).done())
    }

    /// The message inside; an error is the end of the connection, since a
    /// message was changed, repeated or left out on the way.
    pub fn open(&mut self, sealed: &[u8]) -> Result<Vec<u8>> {
        let sealed = Message::read(sealed).context("not a sealed message")?;
        let (Some(signed), Some(tag)) = (sealed.bytes(1), sealed.bytes(2)) else {
            bail!("not a sealed message");
        };
        hmac::verify(&self.into.mac, signed, tag)
            .map_err(|_| anyhow::anyhow!("a message that was changed"))?;
        let signed = Message::read(signed).context("no message inside")?;
        let header = signed.message(1).context("no header")?;
        ensure!(
            header.int(1) == Some(1) && header.int(2) == Some(2),
            "sealed in another way"
        );
        let iv: [u8; 16] = header
            .bytes(5)
            .and_then(|iv| iv.try_into().ok())
            .context("no iv")?;
        let plain = cbc::Decryptor::<Aes256>::new(&self.into.cipher.into(), &iv.into())
            .decrypt_padded_vec_mut::<Pkcs7>(signed.bytes(2).context("no body")?)
            .map_err(|_| anyhow::anyhow!("a body that does not open"))?;
        let plain = Message::read(&plain).context("no message inside")?;
        self.into.count = self
            .into
            .count
            .checked_add(1)
            .context("too many messages")?;
        ensure!(
            plain.int(2) == Some(i64::from(self.into.count)),
            "a message out of its turn"
        );
        Ok(plain.bytes(1).context("no message inside")?.to_vec())
    }
}

/// The sender's half, for the tests: no Quick Share sender runs there.
#[cfg(test)]
pub(super) mod sender {
    use super::*;

    pub struct Sender {
        mine: EphemeralPrivateKey,
        pub init: Vec<u8>,
        pub finish: Vec<u8>,
    }

    impl Sender {
        pub fn new() -> Self {
            let (mine, key) = new_key().unwrap();
            let finish = wrap(CLIENT_FINISH, Out::new().bytes(1, &key));
            let hash = digest::digest(&digest::SHA512, &finish);
            let init = wrap(
                CLIENT_INIT,
                Out::new()
                    .int(1, 1)
                    .bytes(2, &[7; 32])
                    .message(3, Out::new().int(1, CIPHER).bytes(2, hash.as_ref()))
                    .bytes(4, NEXT_PROTOCOL),
            );
            Self { mine, init, finish }
        }

        pub fn done(self, server_init: &[u8]) -> (Channel, [u8; 32]) {
            let answer = unwrap(SERVER_INIT, server_init).unwrap();
            let secret = agree(self.mine, answer.bytes(4).unwrap()).unwrap();
            keys(&secret, &[&self.init[..], server_init].concat(), true)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::sender::Sender;
    use super::*;

    fn pair() -> (Channel, Channel) {
        let sender = Sender::new();
        let (answer, ours) = Handshake::answer(&sender.init).unwrap();
        let (here, a) = ours.finish(&sender.finish).unwrap();
        let (there, b) = sender.done(&answer);
        assert_eq!(a, b);
        (here, there)
    }

    #[test]
    fn both_ends_agree_and_talk_both_ways() {
        let (mut here, mut there) = pair();
        for text in [&b"one"[..], b"", &[9; 5000]] {
            assert_eq!(there.open(&here.seal(text).unwrap()).unwrap(), text);
            assert_eq!(here.open(&there.seal(text).unwrap()).unwrap(), text);
        }
    }

    #[test]
    fn a_message_changed_repeated_or_left_out_ends_it() {
        let (mut here, mut there) = pair();
        let first = there.seal(b"first").unwrap();
        for at in 0..first.len() {
            let mut bad = first.clone();
            bad[at] ^= 1;
            assert!(here.open(&bad).is_err(), "byte {at}");
        }
        assert_eq!(here.open(&first).unwrap(), b"first");
        assert!(here.open(&first).is_err(), "again");
        let (mut here, mut there) = pair();
        there.seal(b"lost").unwrap();
        assert!(here.open(&there.seal(b"next").unwrap()).is_err());
    }

    #[test]
    fn a_key_other_than_the_one_promised_is_refused() {
        let (sender, other) = (Sender::new(), Sender::new());
        let (_, ours) = Handshake::answer(&sender.init).unwrap();
        assert!(ours.finish(&other.finish).is_err());
        assert!(Handshake::answer(&sender.finish).is_err());
        assert!(Handshake::answer(b"\x08\x02").is_err());
    }

    #[test]
    fn a_key_with_zeros_before_it_reads_back() {
        let mut point = [3u8; 65];
        point[0] = 4;
        point[1] = 0;
        point[2] = 0;
        point[33] = 0xff;
        assert_eq!(unwrap_key(&wrap_key(&point)), Some(point));
    }

    /// Worked out by hand from the published loop: signed bytes, and the
    /// sign dropped at the end.
    #[test]
    fn the_number_is_the_published_one() {
        assert_eq!(pin(&[]), "0000");
        assert_eq!(pin(&[1, 1]), "0032");
        assert_eq!(pin(&[0xff]), "0001");
        // 100 + 100 * 31 + 100 * 961 = 99300, less 9 * 9973.
        assert_eq!(pin(&[100, 100, 100]), "9543");
    }

    /// RFC 5869's third case, its first block.
    #[test]
    fn hkdf_is_the_standard_one() {
        let block = hkdf(&[0x0b; 22], &[], &[]);
        assert_eq!(block[..8], [0x8d, 0xa4, 0xe7, 0x75, 0xa5, 0x63, 0xc1, 0x8f]);
    }
}
