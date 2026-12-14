//! The signature of the Windows update feed (ADR-0057): Velopack checks each package against the
//! SHA-256 the feed names, and nothing checks the feed. So the feed, `releases.win.json`, carries
//! an Ed25519 signature of its exact bytes beside it, `releases.win.json.sig`, as Sparkle's
//! appcast carries `EdDSA` on macOS. The app takes the feed only when the signature matches the
//! public key built into it; the release signs it with the owner's private key.
//!
//! Keys and signatures travel as standard base64 (RFC 4648, with padding) on one line: a
//! private key is its 32-byte seed, a public key its 32 bytes, a signature its 64.

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};

/// The file the signature of `releases.win.json` is kept in.
pub const SIGNATURE_SUFFIX: &str = ".sig";

/// Why a feed was not taken. Nothing in it is used when one is returned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedRefusal {
    /// The key built into the app is not a key: a broken build.
    BadPublicKey,
    /// The signature file is not one signature in base64.
    BadSignature,
    /// The signature does not match these bytes and this key.
    Mismatch,
}

impl FeedRefusal {
    /// What the app says when an update is refused for it, in the words of the update window.
    #[must_use]
    pub const fn text(self) -> &'static str {
        match self {
            Self::BadPublicKey => "This copy of Agent Watch has no valid update key.",
            Self::BadSignature | Self::Mismatch => {
                "The update feed is not signed by Agent Watch's key, so it was not used."
            }
        }
    }
}

/// Whether `signature` (the text of the `.sig` file) signs exactly `feed` under `public_key`.
///
/// # Errors
///
/// Why the feed is not to be used.
pub fn verify(feed: &[u8], signature: &str, public_key: &str) -> Result<(), FeedRefusal> {
    let key: [u8; 32] = decode(public_key)
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or(FeedRefusal::BadPublicKey)?;
    let key = VerifyingKey::from_bytes(&key).map_err(|_| FeedRefusal::BadPublicKey)?;
    let signature: [u8; 64] = decode(signature)
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or(FeedRefusal::BadSignature)?;
    key.verify_strict(feed, &Signature::from_bytes(&signature))
        .map_err(|_| FeedRefusal::Mismatch)
}

/// The signature of `feed` under the private key `seed` (the text of the key file), as the
/// `.sig` file holds it; `None` when the key file holds no key.
#[must_use]
pub fn sign(feed: &[u8], seed: &str) -> Option<String> {
    let seed: [u8; 32] = decode(seed)?.try_into().ok()?;
    Some(encode(&SigningKey::from_bytes(&seed).sign(feed).to_bytes()))
}

/// The public key of the private key `seed`, as the app has it built in.
#[must_use]
pub fn public_key(seed: &str) -> Option<String> {
    let seed: [u8; 32] = decode(seed)?.try_into().ok()?;
    Some(encode(
        SigningKey::from_bytes(&seed).verifying_key().as_bytes(),
    ))
}

/// A private key, as its key file holds it, from 32 random bytes.
#[must_use]
pub fn private_key(random: [u8; 32]) -> String {
    encode(&random)
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 with padding.
#[must_use]
pub fn encode(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let joined = chunk.iter().enumerate().fold(0u32, |all, (index, byte)| {
            all | u32::from(*byte) << (16 - 8 * index)
        });
        for place in 0..4 {
            if place <= chunk.len() {
                let index = (joined >> (18 - 6 * place)) & 0x3F;
                let letter = usize::try_from(index)
                    .ok()
                    .and_then(|index| ALPHABET.get(index));
                text.extend(letter.map(|letter| char::from(*letter)));
            } else {
                text.push('=');
            }
        }
    }
    text
}

/// Standard base64 with padding, surrounding white space ignored; `None` for anything else.
#[must_use]
pub fn decode(text: &str) -> Option<Vec<u8>> {
    let text = text.trim().as_bytes();
    if !text.len().is_multiple_of(4) {
        return None;
    }
    let mut bytes = Vec::with_capacity(text.len() / 4 * 3);
    for (number, quad) in text.chunks(4).enumerate() {
        let last = number + 1 == text.len() / 4;
        let padding = quad.iter().rev().take_while(|byte| **byte == b'=').count();
        if padding > 2 || (padding > 0 && !last) {
            return None;
        }
        let mut joined = 0u32;
        for (place, byte) in quad.iter().enumerate() {
            let value = if place >= 4 - padding {
                0
            } else {
                u32::try_from(ALPHABET.iter().position(|letter| letter == byte)?).ok()?
            };
            joined |= value << (18 - 6 * place);
        }
        let [_, first, second, third] = joined.to_be_bytes();
        bytes.extend([first, second, third].into_iter().take(3 - padding));
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 8032's first test vector: the empty message under its key.
    const SEED: &str = "nWGxne/9WmC6hEr0kuwsxERJxWl7MmkZcDusAxyuf2A=";
    const PUBLIC: &str = "11qYAYKxCrfVS/7TyWQHOg7hcvPapiMlrwIaaPcHURo=";

    #[test]
    fn base64_round_trips_every_length() {
        for length in 0..10u8 {
            let bytes: Vec<u8> = (0..length).map(|byte| byte.wrapping_mul(37)).collect();
            assert_eq!(decode(&encode(&bytes)).as_deref(), Some(&bytes[..]));
        }
        assert_eq!(encode(b"foobar"), "Zm9vYmFy");
        assert_eq!(encode(b"fo"), "Zm8=");
        assert_eq!(decode("Zg=="), Some(b"f".to_vec()));
        assert_eq!(decode("Zg="), None);
        assert_eq!(decode("Z=g="), None);
        assert_eq!(decode("Zg==Zg=="), None);
        assert_eq!(decode("Z!=="), None);
    }

    #[test]
    fn the_rfc_key_gives_its_public_key() {
        assert_eq!(public_key(SEED).as_deref(), Some(PUBLIC));
    }

    #[test]
    fn a_signed_feed_is_taken_and_a_changed_one_refused() {
        let feed = br#"{"Assets":[]}"#;
        let signature = sign(feed, SEED).unwrap_or_default();
        assert_eq!(verify(feed, &format!("{signature}\r\n"), PUBLIC), Ok(()));
        assert_eq!(
            verify(br#"{"Assets":[ ]}"#, &signature, PUBLIC),
            Err(FeedRefusal::Mismatch)
        );
    }

    #[test]
    fn another_key_or_a_broken_file_is_refused() {
        let feed = b"feed";
        let other = public_key(&private_key([7; 32])).unwrap_or_default();
        let signature = sign(feed, SEED).unwrap_or_default();
        assert_eq!(verify(feed, &signature, &other), Err(FeedRefusal::Mismatch));
        assert_eq!(
            verify(feed, "not base64", PUBLIC),
            Err(FeedRefusal::BadSignature)
        );
        assert_eq!(verify(feed, "Zm9v", PUBLIC), Err(FeedRefusal::BadSignature));
        assert_eq!(
            verify(feed, &signature, "Zm9v"),
            Err(FeedRefusal::BadPublicKey)
        );
    }
}
