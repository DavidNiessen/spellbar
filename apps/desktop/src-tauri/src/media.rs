//! The `media:` URL scheme serves images that views show in their Markdown: previews of
//! clipboard images, color swatches, contact pictures and image files.
//!
//! A view writes `![](media:clipboard/42)`; the UI turns it into `media://localhost/clipboard/42`
//! (on Windows `http://media.localhost/clipboard/42`). Responses are not cached: clips are
//! private and can be deleted at any time.
//!
//! | Path | Image |
//! | --- | --- |
//! | `/clipboard/<id>` | The preview of clipboard image clip `id`, as PNG |
//! | `/color/<rrggbb[aa]>` | A swatch of the color, as SVG |
//! | `/contact/<token>` | The picture of a contact, else its initials as SVG |
//! | `/file/<token>` | An image file a file view showed, by the token it registered; never a path |
//! | `/picker/<generation>` | The screen capture the color picker shows, as raw RGBA, while it waits |

use tauri::http::{Request, Response, StatusCode, header};
use tauri::{Manager, UriSchemeContext, UriSchemeResponder};

use crate::state::AppState;

/// URL scheme name.
pub const SCHEME: &str = "media";

/// What a `media:` path asks for.
#[derive(Debug, PartialEq, Eq)]
enum Resource {
    ClipboardImage(i64),
    Color(String),
    Contact(String),
    File(String),
    Picker(u32),
}

/// Handles one `media:` request.
#[allow(clippy::needless_pass_by_value, reason = "signature required by Tauri")]
pub fn handle(
    ctx: UriSchemeContext<'_, tauri::Wry>,
    request: Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    match parse(request.uri().path()) {
        Some(Resource::Color(hex)) => {
            responder.respond(response("image/svg+xml", swatch(&hex).into_bytes()));
        }
        Some(Resource::ClipboardImage(id)) => {
            let app = ctx.app_handle().clone();
            // Decrypting and reading can take a moment for large images.
            tauri::async_runtime::spawn_blocking(move || {
                let state = app.state::<AppState>();
                let png = state
                    .clipboard
                    .as_ref()
                    .and_then(|service| service.preview_image(id));
                responder.respond(match png {
                    Some(png) => response("image/png", png),
                    None => status(StatusCode::NOT_FOUND),
                });
            });
        }
        Some(Resource::Contact(token)) => {
            let state = ctx.app_handle().state::<AppState>();
            responder.respond(match state.pim.contacts.avatar(&token) {
                Some((content_type, bytes)) => {
                    let mut response = response(content_type, bytes);
                    // Pictures come from address books: never let an SVG run anything.
                    response.headers_mut().insert(
                        header::CONTENT_SECURITY_POLICY,
                        header::HeaderValue::from_static(
                            "default-src 'none'; style-src 'unsafe-inline'",
                        ),
                    );
                    response.headers_mut().insert(
                        header::X_CONTENT_TYPE_OPTIONS,
                        header::HeaderValue::from_static("nosniff"),
                    );
                    response
                }
                None => status(StatusCode::NOT_FOUND),
            });
        }
        Some(Resource::File(token)) => {
            // Images can be large; read them off the scheme handler's thread.
            tauri::async_runtime::spawn_blocking(move || {
                responder.respond(file_image(&token));
            });
        }
        Some(Resource::Picker(generation)) => {
            responder.respond(match crate::color_picker::pixels(generation) {
                Some(rgba) => {
                    let mut response = response("application/octet-stream", rgba);
                    // The picker page fetches it from its own origin.
                    response.headers_mut().insert(
                        header::ACCESS_CONTROL_ALLOW_ORIGIN,
                        header::HeaderValue::from_static("*"),
                    );
                    response
                }
                None => status(StatusCode::NOT_FOUND),
            });
        }
        None => responder.respond(status(StatusCode::NOT_FOUND)),
    }
}

/// The image file behind a token from file previews.
fn file_image(token: &str) -> Response<Vec<u8>> {
    let Some((path, content_type)) = spellbar_builtins::files::preview_image(token) else {
        return status(StatusCode::NOT_FOUND);
    };
    let too_large = std::fs::metadata(&path).map_or(true, |meta| {
        meta.len() > spellbar_builtins::files::MAX_IMAGE_BYTES
    });
    if too_large {
        return status(StatusCode::NOT_FOUND);
    }
    match std::fs::read(&path) {
        Ok(bytes) => {
            let mut response = response(content_type, bytes);
            // SVG files are documents: never let one run scripts or load anything.
            response.headers_mut().insert(
                header::CONTENT_SECURITY_POLICY,
                header::HeaderValue::from_static("default-src 'none'; style-src 'unsafe-inline'"),
            );
            response.headers_mut().insert(
                header::X_CONTENT_TYPE_OPTIONS,
                header::HeaderValue::from_static("nosniff"),
            );
            response
        }
        Err(error) => {
            log::debug!("cannot read {} for a preview: {error}", path.display());
            status(StatusCode::NOT_FOUND)
        }
    }
}

fn parse(path: &str) -> Option<Resource> {
    let path = path.strip_prefix('/')?;
    if let Some(id) = path.strip_prefix("clipboard/") {
        return id.parse().ok().map(Resource::ClipboardImage);
    }
    if let Some(token) = path.strip_prefix("file/") {
        let valid =
            !token.is_empty() && token.len() <= 16 && token.bytes().all(|b| b.is_ascii_hexdigit());
        return valid.then(|| Resource::File(token.to_owned()));
    }
    if let Some(token) = path.strip_prefix("contact/") {
        let valid = token.len() == 16 && token.bytes().all(|b| b.is_ascii_hexdigit());
        return valid.then(|| Resource::Contact(token.to_owned()));
    }
    if let Some(generation) = path.strip_prefix("picker/") {
        return generation.parse().ok().map(Resource::Picker);
    }
    let hex = path.strip_prefix("color/")?;
    let valid = matches!(hex.len(), 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit());
    valid.then(|| Resource::Color(hex.to_ascii_lowercase()))
}

/// A rounded swatch of `#hex`, over a checkerboard so translucent colors read as such.
fn swatch(hex: &str) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="240" height="120" viewBox="0 0 240 120"><defs><pattern id="c" width="16" height="16" patternUnits="userSpaceOnUse"><rect width="16" height="16" fill="#fff"/><rect width="8" height="8" fill="#ccc"/><rect x="8" y="8" width="8" height="8" fill="#ccc"/></pattern><clipPath id="r"><rect width="240" height="120" rx="12"/></clipPath></defs><g clip-path="url(#r)"><rect width="240" height="120" fill="url(#c)"/><rect width="240" height="120" fill="#{hex}"/></g><rect x="0.5" y="0.5" width="239" height="119" rx="11.5" fill="none" stroke="#000" stroke-opacity="0.12"/></svg>"##
    )
}

fn response(content_type: &str, body: Vec<u8>) -> Response<Vec<u8>> {
    Response::builder()
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CACHE_CONTROL, "no-store")
        .body(body)
        .expect("static headers are valid")
}

fn status(code: StatusCode) -> Response<Vec<u8>> {
    Response::builder()
        .status(code)
        .header(header::CACHE_CONTROL, "no-store")
        .body(Vec::new())
        .expect("static response is valid")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_media_paths() {
        assert_eq!(parse("/clipboard/42"), Some(Resource::ClipboardImage(42)));
        assert_eq!(
            parse("/color/FF8800"),
            Some(Resource::Color("ff8800".into()))
        );
        assert_eq!(
            parse("/color/ff880080"),
            Some(Resource::Color("ff880080".into()))
        );
        assert_eq!(parse("/file/1a"), Some(Resource::File("1a".into())));
        assert_eq!(parse("/picker/7"), Some(Resource::Picker(7)));
        assert_eq!(
            parse("/contact/0123456789abcdef"),
            Some(Resource::Contact("0123456789abcdef".into()))
        );
    }

    #[test]
    fn rejects_anything_else() {
        for path in [
            "/clipboard/x",
            "/clipboard/",
            "/color/fff",
            "/color/ff88zz",
            "/color/ff8800\"/><script>",
            "/other/1",
            "clipboard/1",
            "/file/",
            "/file/../etc",
            "/file/%2Fetc%2Fpasswd",
            "/picker/",
            "/picker/-1",
            "/picker/1/2",
            "/contact/",
            "/contact/12",
            "/contact/0123456789abcdefg",
            "/contact/../../etc/passwd",
        ] {
            assert_eq!(parse(path), None, "{path}");
        }
    }

    #[test]
    fn swatches_fill_with_the_color() {
        assert!(swatch("ff8800").contains(r##"fill="#ff8800""##));
    }
}
