//! Keys and encryption of clipboard content.
//!
//! The app's key is never used directly. Three subkeys are derived from it with BLAKE3's key
//! derivation, each under its own context string, so a value made with one of them says
//! nothing about the others or about the key:
//!
//! - the **content key** encrypts each format with XChaCha20-Poly1305 under a random 24-byte
//!   nonce (random nonces of that length never collide in practice). The associated data
//!   binds the ciphertext to its clip and format: a row moved to another clip or renamed to
//!   another format fails authentication instead of decrypting to the wrong content;
//! - the **identity key** turns a copy's identity into a keyed BLAKE3 hash for
//!   de-duplication. Without the key, a guess of what was copied cannot be confirmed against
//!   the hash;
//! - the **check key** produces the key check value stored next to the history, which tells a
//!   wrong key apart from damaged content when the history is opened.

use std::fmt;

use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use zeroize::{Zeroize, Zeroizing};

use crate::{Error, Result};

/// Length of a clipboard key in bytes.
const KEY_LEN: usize = ClipboardKey::LEN;

/// Length of the random nonce stored with each format.
pub(crate) const NONCE_LEN: usize = 24;

/// Length of an identity hash and of the key check value.
pub(crate) const HASH_LEN: usize = blake3::OUT_LEN;

const CONTENT_CONTEXT: &str = "Spellbar 2026-12-11 clipboard content encryption v1";
const IDENTITY_CONTEXT: &str = "Spellbar 2026-12-11 clipboard identity hash v1";
const CHECK_CONTEXT: &str = "Spellbar 2026-12-11 clipboard key check v1";
const CHECK_MESSAGE: &[u8] = b"spellbar clipboard key check";
const AAD_PREFIX: &[u8] = b"spellbar clipboard format v1\0";

/// The 32-byte secret that clipboard content is encrypted with.
///
/// The app keeps it in the OS keychain and hands it to [`crate::Store::clipboard`]; the store
/// never writes it anywhere. The bytes are overwritten with zeros when the key is dropped, and
/// `Debug` does not print them.
///
/// # How it is used
///
/// The key itself encrypts nothing. Three subkeys are derived from it with BLAKE3's key
/// derivation under distinct context strings:
///
/// - the content key encrypts every format of a clip with XChaCha20-Poly1305 under its own
///   random 24-byte nonce. The associated data binds the ciphertext to its clip and format
///   name, so content moved to another clip or format fails to decrypt
///   ([`crate::Error::Decryption`]) instead of showing the wrong thing;
/// - the identity key makes the keyed BLAKE3 hash used for de-duplication, so the hash
///   stored in the file cannot be used to confirm a guess of what was copied;
/// - the check key makes the key check value that [`crate::Store::clipboard`] compares to
///   tell a different key ([`crate::Error::ClipboardKeyMismatch`]) from damaged content.
pub struct ClipboardKey([u8; KEY_LEN]);

impl ClipboardKey {
    /// Length of a key in bytes.
    pub const LEN: usize = 32;

    /// A key from its bytes, as read from the keychain. The caller should zeroize its own copy
    /// of `bytes` once it has no further use for it.
    pub fn from_bytes(bytes: [u8; KEY_LEN]) -> Self {
        Self(bytes)
    }

    /// A new random key from the operating system's random number generator.
    pub fn generate() -> Result<Self> {
        let mut key = Self([0; KEY_LEN]);
        getrandom::fill(&mut key.0).map_err(Error::Random)?;
        Ok(key)
    }

    /// The key's bytes, for saving a generated key to the keychain.
    pub fn as_bytes(&self) -> &[u8; KEY_LEN] {
        &self.0
    }
}

impl Drop for ClipboardKey {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl fmt::Debug for ClipboardKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ClipboardKey(..)")
    }
}

/// The subkeys derived from a [`ClipboardKey`]. The cipher zeroizes its key on drop, and so
/// does the identity key's wrapper.
pub(crate) struct Keys {
    cipher: XChaCha20Poly1305,
    identity: Zeroizing<[u8; KEY_LEN]>,
    check_value: [u8; HASH_LEN],
}

impl Keys {
    pub(crate) fn derive(key: &ClipboardKey) -> Self {
        let content = Zeroizing::new(blake3::derive_key(CONTENT_CONTEXT, key.as_bytes()));
        let identity = Zeroizing::new(blake3::derive_key(IDENTITY_CONTEXT, key.as_bytes()));
        let check = Zeroizing::new(blake3::derive_key(CHECK_CONTEXT, key.as_bytes()));
        Self {
            cipher: XChaCha20Poly1305::new((&*content).into()),
            identity,
            check_value: *blake3::keyed_hash(&check, CHECK_MESSAGE).as_bytes(),
        }
    }

    /// The value stored to recognise this key later. It is a keyed hash of a constant, so it
    /// reveals nothing about the key.
    pub(crate) fn check_value(&self) -> &[u8; HASH_LEN] {
        &self.check_value
    }

    /// Whether a stored key check value was made with this key. Compared in constant time.
    pub(crate) fn matches_check_value(&self, stored: &[u8]) -> bool {
        blake3::Hash::from_bytes(self.check_value) == *stored
    }

    /// The keyed hash of a copy's identity.
    pub(crate) fn identity_hash(&self, identity: &[u8]) -> [u8; HASH_LEN] {
        *blake3::keyed_hash(&self.identity, identity).as_bytes()
    }

    /// Encrypts one format of a clip under a fresh random nonce. Returns the nonce and the
    /// ciphertext with its tag.
    pub(crate) fn encrypt(
        &self,
        identity_hash: &[u8; HASH_LEN],
        format: &str,
        plaintext: &[u8],
    ) -> Result<([u8; NONCE_LEN], Vec<u8>)> {
        let mut nonce = [0; NONCE_LEN];
        getrandom::fill(&mut nonce).map_err(Error::Random)?;
        let aad = associated_data(identity_hash, format);
        let ciphertext = self
            .cipher
            .encrypt(
                &XNonce::from(nonce),
                Payload {
                    msg: plaintext,
                    aad: &aad,
                },
            )
            .map_err(|_| Error::Encryption)?;
        Ok((nonce, ciphertext))
    }

    /// Decrypts one format of a clip. `None` when the content fails authentication: wrong key,
    /// damaged or moved row, or a nonce of the wrong length.
    pub(crate) fn decrypt(
        &self,
        identity_hash: &[u8],
        format: &str,
        nonce: &[u8],
        ciphertext: &[u8],
    ) -> Option<Vec<u8>> {
        let nonce = <&XNonce>::try_from(nonce).ok()?;
        let aad = associated_data(identity_hash, format);
        self.cipher
            .decrypt(
                nonce,
                Payload {
                    msg: ciphertext,
                    aad: &aad,
                },
            )
            .ok()
    }
}

/// What a format's ciphertext is bound to: a version tag, the clip's identity hash (unique per
/// clip, and itself keyed) and the format name. The hash has a fixed length, so the format
/// name that follows it is unambiguous.
fn associated_data(identity_hash: &[u8], format: &str) -> Vec<u8> {
    let mut aad = Vec::with_capacity(AAD_PREFIX.len() + identity_hash.len() + format.len());
    aad.extend_from_slice(AAD_PREFIX);
    aad.extend_from_slice(identity_hash);
    aad.extend_from_slice(format.as_bytes());
    aad
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys_for(byte: u8) -> Keys {
        Keys::derive(&ClipboardKey::from_bytes([byte; KEY_LEN]))
    }

    #[test]
    fn subkeys_are_distinct_and_deterministic() {
        let a = keys_for(1);
        let again = keys_for(1);
        let b = keys_for(2);
        assert_eq!(a.check_value(), again.check_value());
        assert_ne!(a.check_value(), b.check_value());
        assert_eq!(a.identity_hash(b"hello"), again.identity_hash(b"hello"));
        assert_ne!(a.identity_hash(b"hello"), b.identity_hash(b"hello"));
        // Keyed: not the plain hash of the identity, nor the key's own keyed hash.
        assert_ne!(
            a.identity_hash(b"hello"),
            *blake3::hash(b"hello").as_bytes()
        );
        let raw = ClipboardKey::from_bytes([1; KEY_LEN]);
        assert_ne!(
            a.identity_hash(b"hello"),
            *blake3::keyed_hash(raw.as_bytes(), b"hello").as_bytes()
        );
        assert_ne!(*a.identity, *raw.as_bytes());
    }

    #[test]
    fn checks_the_key() {
        let a = keys_for(1);
        assert!(a.matches_check_value(a.check_value()));
        assert!(!a.matches_check_value(keys_for(2).check_value()));
        assert!(!a.matches_check_value(&a.check_value()[..HASH_LEN - 1]));
        assert!(!a.matches_check_value(&[]));
    }

    #[test]
    fn encrypts_with_bound_associated_data() {
        let keys = keys_for(7);
        let clip = keys.identity_hash(b"one");
        let other = keys.identity_hash(b"two");
        let (nonce, ciphertext) = keys.encrypt(&clip, "text/plain", b"secret").expect("seal");
        assert_eq!(ciphertext.len(), b"secret".len() + 16);
        assert_eq!(
            keys.decrypt(&clip, "text/plain", &nonce, &ciphertext)
                .as_deref(),
            Some(&b"secret"[..])
        );
        assert!(
            keys.decrypt(&other, "text/plain", &nonce, &ciphertext)
                .is_none()
        );
        assert!(
            keys.decrypt(&clip, "text/html", &nonce, &ciphertext)
                .is_none()
        );
        assert!(
            keys.decrypt(&clip, "text/plain", &nonce[1..], &ciphertext)
                .is_none()
        );
        let wrong = keys_for(8);
        assert!(
            wrong
                .decrypt(&clip, "text/plain", &nonce, &ciphertext)
                .is_none()
        );
    }

    #[test]
    fn nonces_are_fresh() {
        let keys = keys_for(3);
        let clip = keys.identity_hash(b"x");
        let (n1, c1) = keys.encrypt(&clip, "text/plain", b"same").expect("seal");
        let (n2, c2) = keys.encrypt(&clip, "text/plain", b"same").expect("seal");
        assert_ne!(n1, n2);
        assert_ne!(c1, c2);
    }

    #[test]
    fn generated_keys_differ_and_debug_hides_them() {
        let a = ClipboardKey::generate().expect("random");
        let b = ClipboardKey::generate().expect("random");
        assert_ne!(a.as_bytes(), b.as_bytes());
        let key = ClipboardKey::from_bytes([0xAB; KEY_LEN]);
        let shown = format!("{key:?}");
        assert_eq!(shown, "ClipboardKey(..)");
    }
}
