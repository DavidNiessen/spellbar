//! Folding names and queries so that matching ignores case and accents, and converting file
//! names to and from the bytes the index stores.

use std::borrow::Cow;
use std::ffi::{OsStr, OsString};

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// `text` in lower case, decomposed, without combining marks: "Café.TXT" and "cafe\u{301}.txt"
/// both become "cafe.txt". ASCII text only changes case.
pub(crate) fn fold(text: &str) -> Cow<'_, str> {
    if text.is_ascii() {
        if text.bytes().any(|b| b.is_ascii_uppercase()) {
            return Cow::Owned(text.to_ascii_lowercase());
        }
        return Cow::Borrowed(text);
    }
    Cow::Owned(
        text.nfd()
            .flat_map(char::to_lowercase)
            .filter(|c| !is_combining_mark(*c) && *c != '\0')
            .collect(),
    )
}

/// The bytes the index stores for a file name. On Unix every name can be stored as it is; on
/// Windows names must be valid Unicode (nearly all are), others are not indexed.
#[cfg_attr(
    unix,
    allow(clippy::unnecessary_wraps, reason = "Windows names can fail")
)]
pub(crate) fn name_bytes(name: &OsStr) -> Option<Cow<'_, [u8]>> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt as _;
        Some(Cow::Borrowed(name.as_bytes()))
    }
    #[cfg(not(unix))]
    {
        name.to_str().map(|name| Cow::Borrowed(name.as_bytes()))
    }
}

/// The file name for bytes from [`name_bytes`].
pub(crate) fn os_name(bytes: &[u8]) -> OsString {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt as _;
        OsString::from_vec(bytes.to_vec())
    }
    #[cfg(not(unix))]
    {
        OsString::from(String::from_utf8_lossy(bytes).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_case_and_accents() {
        assert_eq!(fold("readme.md"), "readme.md");
        assert!(matches!(fold("readme.md"), Cow::Borrowed(_)));
        assert_eq!(fold("README.md"), "readme.md");
        assert_eq!(fold("Café.TXT"), "cafe.txt");
        assert_eq!(fold("Cafe\u{301}"), "cafe");
        assert_eq!(fold("Straße"), "straße");
        assert_eq!(fold("ÄÖÜ"), "aou");
        assert_eq!(fold("日本語"), "日本語");
    }

    #[test]
    fn names_round_trip() {
        let name = OsStr::new("Résumé 2026.pdf");
        let bytes = name_bytes(name).expect("unicode name");
        assert_eq!(os_name(&bytes), name);
    }
}
