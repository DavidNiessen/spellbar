//! Signatures (extensions spec, section 7.4): the official marketplace's CI signs its
//! catalogue and every package it builds with a minisign key (Ed25519, pre-hashed with
//! BLAKE2b-512, the format of `minisign -S`), and the app checks them against public keys
//! it carries.
//!
//! - `index.json.minisig` signs the catalogue. Its trusted comment is
//!   `{"catalogue":1,"name":"spellbar","generated":"<RFC 3339>"}`, so a signature cannot be
//!   moved to another marketplace's catalogue, and an older catalogue cannot pass for newer
//!   than it is.
//! - `<id>-<version>.spellbar.minisig` is the package's **build attestation**: the
//!   signature covers the package's bytes, and its trusted comment says what was built from
//!   where: `{"attestation":1,"id":"…","version":"…","sha256":"…","repository":"…",
//!   "commit":"…","path":"…","builder":"…"}`.
//!
//! A signature whose trusted comment does not match what the catalogue says is refused like
//! a bad signature.

use minisign_verify::{PublicKey, Signature};
use serde::{Deserialize, Serialize};

/// Public keys of the official marketplace, in minisign's base64 form. Every key listed is
/// trusted, so a new key ships in an app release before the CI signs with it (see
/// `extensions/KEYS.md` for how keys are made, kept and rotated).
///
/// Empty until the marketplace's first key is generated: then the official catalogue is
/// refused as unsigned and the store says so.
pub const OFFICIAL_KEYS: &[&str] = &[];

/// Why a signature was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SignatureError {
    /// No key to check against.
    #[error("no public key is configured to check its signature")]
    NoKey,
    /// The key text is not a minisign public key.
    #[error("the public key is not valid: {0}")]
    BadKey(String),
    /// The signature file cannot be read.
    #[error("the signature is not valid: {0}")]
    BadSignature(String),
    /// The signature does not match the data, or was made by another key.
    #[error("the signature does not match ({0})")]
    Mismatch(String),
    /// The signature is good but says something else than expected.
    #[error("the signed statement does not match: {0}")]
    Statement(String),
}

/// Keys a marketplace's signatures are checked against.
#[derive(Debug, Clone)]
pub struct TrustedKeys(Vec<PublicKey>);

impl TrustedKeys {
    /// Parses keys given as minisign's base64 line or as a whole `.pub` file.
    pub fn parse<'a>(keys: impl IntoIterator<Item = &'a str>) -> Result<Self, SignatureError> {
        keys.into_iter()
            .map(|key| {
                let key = key.trim();
                if key.contains('\n') {
                    PublicKey::decode(key)
                } else {
                    PublicKey::from_base64(key)
                }
                .map_err(|error| SignatureError::BadKey(error.to_string()))
            })
            .collect::<Result<_, _>>()
            .map(Self)
    }

    /// The official marketplace's keys.
    pub fn official() -> Self {
        Self::parse(OFFICIAL_KEYS.iter().copied()).unwrap_or_else(|error| {
            unreachable!("the official keys are checked by a test: {error}")
        })
    }

    /// Whether no key is configured.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Checks that one of the keys signed `data`; returns the trusted comment.
    pub fn verify(&self, data: &[u8], signature: &str) -> Result<String, SignatureError> {
        if self.0.is_empty() {
            return Err(SignatureError::NoKey);
        }
        let signature = Signature::decode(signature)
            .map_err(|error| SignatureError::BadSignature(error.to_string()))?;
        let mut last = None;
        for key in &self.0 {
            // Only pre-hashed signatures: legacy ones sign the whole file in memory.
            match key.verify(data, &signature, false) {
                Ok(()) => return Ok(signature.trusted_comment().to_owned()),
                Err(error) => last = Some(error.to_string()),
            }
        }
        Err(SignatureError::Mismatch(last.unwrap_or_default()))
    }
}

/// What a catalogue signature states.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogueStatement {
    /// Format version, 1.
    pub catalogue: u32,
    /// The marketplace's name.
    pub name: String,
    /// The catalogue's `generated` time.
    pub generated: String,
}

/// What a build attestation states.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Attestation {
    /// Format version, 1.
    pub attestation: u32,
    /// The plugin's ID.
    pub id: String,
    /// The plugin's version.
    pub version: String,
    /// The package's SHA-256.
    pub sha256: String,
    /// The repository built from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    /// The commit built from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    /// The plugin's folder in that repository.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// What built it: the CI run's URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub builder: Option<String>,
}

/// Checks the signature of a catalogue of marketplace `name`.
pub fn verify_catalogue(
    keys: &TrustedKeys,
    catalogue: &[u8],
    signature: &str,
    name: &str,
    generated: &str,
) -> Result<CatalogueStatement, SignatureError> {
    let comment = keys.verify(catalogue, signature)?;
    let statement: CatalogueStatement = serde_json::from_str(&comment)
        .map_err(|error| SignatureError::Statement(format!("{comment}: {error}")))?;
    if statement.catalogue != 1 || statement.name != name || statement.generated != generated {
        return Err(SignatureError::Statement(format!(
            "it signs catalogue \"{}\" of {}, not \"{name}\" of {generated}",
            statement.name, statement.generated
        )));
    }
    Ok(statement)
}

/// Checks the build attestation of `package`, which the catalogue lists as `version` of
/// `id` with SHA-256 `sha256`.
pub fn verify_attestation(
    keys: &TrustedKeys,
    package: &[u8],
    signature: &str,
    id: &str,
    version: &str,
    sha256: &str,
) -> Result<Attestation, SignatureError> {
    let comment = keys.verify(package, signature)?;
    let attestation: Attestation = serde_json::from_str(&comment)
        .map_err(|error| SignatureError::Statement(format!("{comment}: {error}")))?;
    if attestation.attestation != 1
        || attestation.id != id
        || attestation.version != version
        || attestation.sha256 != sha256
    {
        return Err(SignatureError::Statement(format!(
            "it attests {} {} ({}), not {id} {version} ({sha256})",
            attestation.id, attestation.version, attestation.sha256
        )));
    }
    Ok(attestation)
}

#[cfg(test)]
pub(crate) mod tests {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use blake2::{Blake2b512, Digest};
    use ed25519_dalek::{Signer, SigningKey};

    use super::*;

    /// A minisign key for tests, made from a fixed seed.
    pub(crate) struct TestKey {
        key: SigningKey,
        id: [u8; 8],
    }

    impl TestKey {
        pub(crate) fn new(seed: u8) -> Self {
            Self {
                key: SigningKey::from_bytes(&[seed; 32]),
                id: [seed, 1, 2, 3, 4, 5, 6, 7],
            }
        }

        /// The public key as minisign's base64 line.
        pub(crate) fn public(&self) -> String {
            let mut bytes = b"Ed".to_vec();
            bytes.extend_from_slice(&self.id);
            bytes.extend_from_slice(self.key.verifying_key().as_bytes());
            STANDARD.encode(bytes)
        }

        /// A `.minisig` file for `data` with `comment` as the trusted comment, as
        /// `minisign -S` writes it.
        pub(crate) fn sign(&self, data: &[u8], comment: &str) -> String {
            let digest = Blake2b512::digest(data);
            let signature = self.key.sign(&digest).to_bytes();
            let mut first = b"ED".to_vec();
            first.extend_from_slice(&self.id);
            first.extend_from_slice(&signature);
            let mut global = signature.to_vec();
            global.extend_from_slice(comment.as_bytes());
            let global = self.key.sign(&global).to_bytes();
            format!(
                "untrusted comment: test signature\n{}\ntrusted comment: {comment}\n{}\n",
                STANDARD.encode(first),
                STANDARD.encode(global)
            )
        }
    }

    #[test]
    fn the_official_keys_parse() {
        assert_eq!(TrustedKeys::official().0.len(), OFFICIAL_KEYS.len());
    }

    #[test]
    fn verifies_catalogues() {
        let key = TestKey::new(7);
        let keys = TrustedKeys::parse([key.public().as_str()]).expect("keys");
        let data = br#"{"format":1}"#;
        let comment = r#"{"catalogue":1,"name":"spellbar","generated":"2026-12-12T10:00:00Z"}"#;
        let signature = key.sign(data, comment);
        verify_catalogue(&keys, data, &signature, "spellbar", "2026-12-12T10:00:00Z")
            .expect("good");
        // Another marketplace's name or time.
        assert!(matches!(
            verify_catalogue(&keys, data, &signature, "acme", "2026-12-12T10:00:00Z"),
            Err(SignatureError::Statement(_))
        ));
        assert!(matches!(
            verify_catalogue(&keys, data, &signature, "spellbar", "2027-01-01T00:00:00Z"),
            Err(SignatureError::Statement(_))
        ));
        // Changed data, another key, no key.
        assert!(matches!(
            verify_catalogue(&keys, b"{}", &signature, "spellbar", "2026-12-12T10:00:00Z"),
            Err(SignatureError::Mismatch(_))
        ));
        let other = TrustedKeys::parse([TestKey::new(8).public().as_str()]).expect("keys");
        assert!(matches!(
            other.verify(data, &signature),
            Err(SignatureError::Mismatch(_))
        ));
        assert_eq!(
            TrustedKeys::parse([])
                .expect("none")
                .verify(data, &signature),
            Err(SignatureError::NoKey)
        );
        assert!(matches!(
            keys.verify(data, "garbage"),
            Err(SignatureError::BadSignature(_))
        ));
        assert!(matches!(
            TrustedKeys::parse(["not a key"]),
            Err(SignatureError::BadKey(_))
        ));
    }

    #[test]
    fn verifies_attestations() {
        let key = TestKey::new(9);
        let keys = TrustedKeys::parse([key.public().as_str()]).expect("keys");
        let package = b"package bytes";
        let sha = crate::package::sha256_hex(package);
        let comment = format!(
            r#"{{"attestation":1,"id":"spellbar.timer","version":"1.0.0","sha256":"{sha}","repository":"https://github.com/DavidNiessen/spellbar","commit":"3f9c2e1aa3f9c2e1aa3f9c2e1aa3f9c2e1aa3f9c","path":"extensions/spellbar.timer"}}"#
        );
        let signature = key.sign(package, &comment);
        let attestation =
            verify_attestation(&keys, package, &signature, "spellbar.timer", "1.0.0", &sha)
                .expect("good");
        assert_eq!(
            attestation.path.as_deref(),
            Some("extensions/spellbar.timer")
        );
        assert!(matches!(
            verify_attestation(&keys, package, &signature, "spellbar.timer", "1.0.1", &sha),
            Err(SignatureError::Statement(_))
        ));
        assert!(matches!(
            verify_attestation(&keys, package, &signature, "spellbar.other", "1.0.0", &sha),
            Err(SignatureError::Statement(_))
        ));
    }

    /// What `spellbar-plugin marketplace build --key` wrote (Node's `Ed25519` and `BLAKE2b`,
    /// the CLI's zip writer), checked here so the two implementations agree: the catalogue's
    /// signature, the package's attestation, its checksum and its reproducible layout.
    #[test]
    fn verifies_what_the_cli_signs() {
        let fixtures =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cli-signed");
        let read = |name: &str| std::fs::read(fixtures.join(name)).expect(name);
        let text = |name: &str| String::from_utf8(read(name)).expect(name);
        let keys = TrustedKeys::parse([text("key.pub").as_str()]).expect("keys");
        let index = read("index.json");
        let catalogue =
            crate::formats::Catalogue::parse(&String::from_utf8_lossy(&index)).expect("catalogue");
        verify_catalogue(
            &keys,
            &index,
            &text("index.json.minisig"),
            &catalogue.marketplace.name,
            &catalogue.generated,
        )
        .expect("the CLI's catalogue signature verifies");

        let entry = &catalogue.plugins[0];
        let package = entry.package.as_ref().expect("package");
        let bytes = read(&package.url);
        assert_eq!(crate::package::sha256_hex(&bytes), package.sha256);
        verify_attestation(
            &keys,
            &bytes,
            &text(package.attestation.as_deref().expect("attestation")),
            entry.id.as_str(),
            &entry.version.to_string(),
            &package.sha256,
        )
        .expect("the CLI's attestation verifies");
        let info = crate::package::inspect(&bytes).expect("zip");
        assert!(info.reproducible, "{:?}", info.files);
        let dir = tempfile::tempdir().expect("tempdir");
        crate::package::unpack(&bytes, &dir.path().join("hello")).expect("unpack");
        spellbar_plugin::Package::load(&dir.path().join("hello")).expect("loads");
    }
}
