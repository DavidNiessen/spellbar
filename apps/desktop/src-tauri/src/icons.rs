//! The `icon:` URL scheme serves application icons to the UI as PNG images.
//!
//! URLs look like `icon://localhost/app/<url-encoded app id>?size=64` (on Windows the
//! webview maps custom schemes to `http://icon.localhost/...`). Icons are loaded on a worker
//! thread and cached in memory, so scrolling a list of apps never blocks the UI or the main
//! thread.

use std::num::NonZeroUsize;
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

type Cache = Mutex<LruCache<(String, u32), Arc<Vec<u8>>>>;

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
    let Some((app_id, size)) = parse(request.uri().path(), request.uri().query()) else {
        responder.respond(status(StatusCode::BAD_REQUEST));
        return;
    };

    let key = (app_id, size);
    if let Some(png) = cache()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&key)
    {
        responder.respond(png_response(png));
        return;
    }

    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let Some(entry) = state.apps.entry_by_app_id(&key.0) else {
            responder.respond(status(StatusCode::NOT_FOUND));
            return;
        };
        match glinto_platform::apps::load_icon(&entry.icon, key.1) {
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
                log::debug!("no icon for {}: {error}", key.0);
                responder.respond(status(StatusCode::NOT_FOUND));
            }
        }
    });
}

/// Parses `/app/<id>` and `size=<n>`.
fn parse(path: &str, query: Option<&str>) -> Option<(String, u32)> {
    let encoded = path.strip_prefix("/app/")?;
    let app_id = percent_decode(encoded)?;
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
    (!app_id.is_empty()).then_some((app_id, size))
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
        assert_eq!(
            parse("/app/org.gnome.Terminal.desktop", Some("size=64")),
            Some(("org.gnome.Terminal.desktop".into(), 64))
        );
        assert_eq!(
            parse("/app/C%3A%5CPrograms%5CEditor.lnk", Some("size=40")),
            Some((r"C:\Programs\Editor.lnk".into(), 64))
        );
        assert_eq!(parse("/app/a", None), Some(("a".into(), 64)));
        assert_eq!(parse("/app/a", Some("size=9999")), Some(("a".into(), 256)));
    }

    #[test]
    fn rejects_malformed_urls() {
        assert_eq!(parse("/other/a", None), None);
        assert_eq!(parse("/app/", None), None);
        assert_eq!(parse("/app/%zz", None), None);
        assert_eq!(parse("/app/%e2%82", None), None);
    }
}
