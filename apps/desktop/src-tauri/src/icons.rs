//! The `icon:` URL scheme serves application and file icons to the UI as PNG images.
//!
//! URLs look like `icon://localhost/app/<url-encoded app id>?size=64` for applications and
//! `icon://localhost/file/<url-encoded absolute path>?size=64` for the file manager icon of
//! a file or folder, and `icon://localhost/image/<url-encoded absolute path>?size=64` for an
//! image file drawn as an icon, such as a script command's (on Windows the webview maps
//! custom schemes to
//! `http://icon.localhost/...`). Icons are loaded on a worker thread and cached in memory, so
//! scrolling a list never blocks the UI or the main thread.

use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use lru::LruCache;
use tauri::http::{Request, Response, StatusCode, header};
use tauri::{Manager, UriSchemeContext, UriSchemeResponder};

use crate::state::AppState;

/// URL scheme name.
pub const SCHEME: &str = "icon";
/// Icons kept in memory. At 64 px an icon is a few kilobytes.
const CACHE_CAPACITY: usize = 512;
/// Sizes the UI may ask for; anything else is rounded up to the next one.
const SIZES: [u32; 4] = [32, 64, 128, 256];

/// What an `icon:` URL asks for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Target {
    /// An application, by app ID.
    App(String),
    /// A file or folder, by absolute path.
    File(PathBuf),
    /// An image file shown as the icon itself. It is decoded and encoded again as PNG, so
    /// whatever the path holds, only a picture comes back.
    Image(PathBuf),
}

type Cache = Mutex<LruCache<(Target, u32), Arc<Vec<u8>>>>;

fn cache() -> &'static Cache {
    static CACHE: OnceLock<Cache> = OnceLock::new();
    CACHE.get_or_init(|| {
        Mutex::new(LruCache::new(
            NonZeroUsize::new(CACHE_CAPACITY).expect("capacity is non-zero"),
        ))
    })
}

/// Handles one `icon:` request.
#[allow(clippy::needless_pass_by_value, reason = "signature required by Tauri")]
pub fn handle(
    ctx: UriSchemeContext<'_, tauri::Wry>,
    request: Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    let app = ctx.app_handle().clone();
    let Some(key) = parse(request.uri().path(), request.uri().query()) else {
        responder.respond(status(StatusCode::BAD_REQUEST));
        return;
    };

    if let Some(png) = cache()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&key)
    {
        responder.respond(png_response(png));
        return;
    }

    tauri::async_runtime::spawn_blocking(move || {
        let loaded = match &key.0 {
            Target::App(app_id) => {
                let state = app.state::<AppState>();
                let Some(entry) = state.apps.entry_by_app_id(app_id) else {
                    responder.respond(status(StatusCode::NOT_FOUND));
                    return;
                };
                spellbar_platform::apps::load_icon(&entry.icon, key.1)
            }
            Target::File(path) => spellbar_platform::files::load_icon(path, None, key.1),
            Target::Image(path) => spellbar_platform::apps::load_icon(
                &spellbar_platform::apps::IconRef::File(path.clone()),
                key.1,
            ),
        };
        match loaded {
            Ok(Some(png)) => {
                let png = Arc::new(png);
                responder.respond(png_response(&png));
                cache()
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .put(key, png);
            }
            Ok(None) => responder.respond(status(StatusCode::NOT_FOUND)),
            Err(error) => {
                log::debug!("no icon for {:?}: {error}", key.0);
                responder.respond(status(StatusCode::NOT_FOUND));
            }
        }
    });
}

/// Parses `/app/<id>`, `/file/<absolute path>` or `/image/<absolute path>`, and `size=<n>`.
fn parse(path: &str, query: Option<&str>) -> Option<(Target, u32)> {
    let absolute = |encoded: &str| {
        let path = PathBuf::from(percent_decode(encoded)?);
        Path::is_absolute(&path).then_some(path)
    };
    let target = if let Some(encoded) = path.strip_prefix("/app/") {
        Target::App(percent_decode(encoded).filter(|id| !id.is_empty())?)
    } else if let Some(encoded) = path.strip_prefix("/image/") {
        Target::Image(absolute(encoded)?)
    } else {
        Target::File(absolute(path.strip_prefix("/file/")?)?)
    };
    let requested = query
        .into_iter()
        .flat_map(|q| q.split('&'))
        .find_map(|pair| pair.strip_prefix("size="))
        .and_then(|value| value.parse::<u32>().ok())
        .unwrap_or(64);
    let size = SIZES
        .into_iter()
        .find(|&s| s >= requested)
        .unwrap_or(SIZES[SIZES.len() - 1]);
    Some((target, size))
}

/// Decodes `%XX` escapes. Returns `None` for malformed input or invalid UTF-8.
fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = input.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn png_response(png: &[u8]) -> Response<Vec<u8>> {
    Response::builder()
        .header(header::CONTENT_TYPE, "image/png")
        .header(header::CACHE_CONTROL, "max-age=3600")
        .body(png.to_vec())
        .expect("static headers are valid")
}

fn status(code: StatusCode) -> Response<Vec<u8>> {
    Response::builder()
        .status(code)
        .body(Vec::new())
        .expect("static response is valid")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_app_icon_urls() {
        let app = |id: &str| Target::App(id.into());
        assert_eq!(
            parse("/app/org.gnome.Terminal.desktop", Some("size=64")),
            Some((app("org.gnome.Terminal.desktop"), 64))
        );
        assert_eq!(
            parse("/app/C%3A%5CPrograms%5CEditor.lnk", Some("size=40")),
            Some((app(r"C:\Programs\Editor.lnk"), 64))
        );
        assert_eq!(parse("/app/a", None), Some((app("a"), 64)));
        assert_eq!(parse("/app/a", Some("size=9999")), Some((app("a"), 256)));
    }

    #[test]
    #[cfg(unix)]
    fn parses_file_icon_urls() {
        assert_eq!(
            parse("/file/%2Fhome%2Fme%2Fa%20b.pdf", Some("size=32")),
            Some((Target::File("/home/me/a b.pdf".into()), 32))
        );
        assert_eq!(
            parse("/image/%2Fhome%2Fme%2Ficon.png", None),
            Some((Target::Image("/home/me/icon.png".into()), 64))
        );
    }

    #[test]
    fn rejects_malformed_urls() {
        assert_eq!(parse("/other/a", None), None);
        assert_eq!(parse("/app/", None), None);
        assert_eq!(parse("/app/%zz", None), None);
        assert_eq!(parse("/app/%e2%82", None), None);
        assert_eq!(parse("/file/relative.txt", None), None);
        assert_eq!(parse("/file/", None), None);
        assert_eq!(parse("/image/icon.png", None), None);
    }
}
