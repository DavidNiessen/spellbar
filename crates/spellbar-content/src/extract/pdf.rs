//! The text of a PDF, read by `pdf-extract`. Damaged files can make it panic; that is caught
//! and reported as an unreadable file.

use super::ExtractError;

pub(super) fn to_text(bytes: &[u8]) -> Result<String, ExtractError> {
    let result = std::panic::catch_unwind(|| pdf_extract::extract_text_from_mem(bytes));
    match result {
        Ok(Ok(text)) => Ok(text),
        Ok(Err(error)) => Err(ExtractError::Unreadable(format!("PDF: {error}"))),
        Err(_) => Err(ExtractError::Unreadable(
            "PDF: the file could not be read".into(),
        )),
    }
}
