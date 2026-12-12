//! The `widget-canvas:` URL scheme serves the files of canvas widgets (EXT-5) to their frames.
//!
//! A canvas widget's card is a sandboxed `<iframe>` (`sandbox="allow-scripts"`: an opaque
//! origin, no same-origin access, no forms, popups or navigation of the window) whose page
//! comes from `widget-canvas://localhost/<plugin>/<widget>/<file>` (on Windows
//! `http://widget-canvas.localhost/...`). Only files inside the folder of the widget's entry
//! are served, only while the plugin is loaded and turned on, and every response carries a
//! strict policy: nothing loads from anywhere but this scheme, no network (`connect-src
//! 'none'`; a frame asks for web requests through the bridge, which the broker checks against
//! the plugin's `network` capability), no nested frames, workers or plugins.
//!
//! HTML pages get the bridge (`/__spellbar__/bridge.js`) as their first script: the narrow
//! API of `window.spellbar` over `postMessage`, and the throttling of timers and animation
//! frames. The window that shows the frame answers its calls with [`canvas_call`].

use std::path::{Component, Path, PathBuf};

use serde_json::Value;
use spellbar_builtins::plugins::widgets::parse_widget_id;
use spellbar_plugin::PluginId;
use tauri::http::{Request, Response, StatusCode, header};
use tauri::{Manager, State, UriSchemeContext, UriSchemeResponder};

use crate::error::CommandError;
use crate::state::AppState;

/// URL scheme name.
pub const SCHEME: &str = "widget-canvas";

/// Path of the bridge script on the scheme.
pub const BRIDGE_PATH: &str = "/__spellbar__/bridge.js";

/// The bridge script.
const BRIDGE: &str = include_str!("canvas_bridge.js");

/// Largest file served, so a frame cannot make the app read huge files.
const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;

/// The policy of every response. Scripts, styles, images, fonts and media come from the
/// scheme or inline data; nothing else loads.
const POLICY: &str = "default-src 'none'; \
     script-src widget-canvas: http://widget-canvas.localhost; \
     style-src widget-canvas: http://widget-canvas.localhost 'unsafe-inline'; \
     img-src widget-canvas: http://widget-canvas.localhost data: blob:; \
     font-src widget-canvas: http://widget-canvas.localhost data:; \
     media-src widget-canvas: http://widget-canvas.localhost data: blob:; \
     connect-src 'none'; frame-src 'none'; child-src 'none'; worker-src 'none'; \
     object-src 'none'; base-uri 'none'; form-action 'none'";

/// Features a frame never gets.
const PERMISSIONS_POLICY: &str = "camera=(), microphone=(), geolocation=(), usb=(), \
     serial=(), hid=(), bluetooth=(), payment=(), clipboard-read=(), clipboard-write=(), \
     display-capture=(), fullscreen=()";

/// What a `widget-canvas:` path asks for.
#[derive(Debug, PartialEq, Eq)]
enum Resource {
    Bridge,
    File {
        plugin: PluginId,
        widget: String,
        /// Inside the folder of the widget's entry, without `..`.
        relative: PathBuf,
    },
}

fn parse(path: &str) -> Option<Resource> {
    if path == BRIDGE_PATH {
        return Some(Resource::Bridge);
    }
    let decoded = percent_encoding::percent_decode_str(path)
        .decode_utf8()
        .ok()?;
    let mut parts = decoded.trim_start_matches('/').splitn(3, '/');
    let plugin = PluginId::parse(parts.next()?).ok()?;
    let widget = parts.next().filter(|name| !name.is_empty())?.to_owned();
    let rest = parts.next().filter(|rest| !rest.is_empty())?;
    let relative = PathBuf::from(rest);
    // Plain names only: no `..`, roots, prefixes or `.`.
    if !relative
        .components()
        .all(|component| matches!(component, Component::Normal(_)))
        || rest.contains('\\')
    {
        return None;
    }
    Some(Resource::File {
        plugin,
        widget,
        relative,
    })
}

/// The file `relative` inside `folder`, if it is one there, without following links out.
fn resolve(folder: &Path, relative: &Path) -> Option<PathBuf> {
    let root = folder.canonicalize().ok()?;
    let file = root.join(relative).canonicalize().ok()?;
    (file.starts_with(&root) && file.is_file()).then_some(file)
}

/// The content type of a file the scheme serves; `None` for kinds it does not serve.
fn content_type(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match extension.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "txt" => "text/plain; charset=utf-8",
        "wasm" => "application/wasm",
        _ => return None,
    })
}

/// `html` with the bridge as its first script.
fn with_bridge(html: &str) -> String {
    let tag = format!("<script src=\"{BRIDGE_PATH}\"></script>");
    let lower = html.to_ascii_lowercase();
    // After `<head …>` when there is one, else after the doctype, else first.
    let at = lower
        .find("<head")
        .and_then(|start| lower[start..].find('>').map(|end| start + end + 1))
        .or_else(|| {
            lower
                .find("<!doctype")
                .and_then(|start| lower[start..].find('>').map(|end| start + end + 1))
        })
        .unwrap_or(0);
    format!("{}{tag}{}", &html[..at], &html[at..])
}

/// A response with the strict headers every canvas file carries.
fn response(content_type: &str, body: Vec<u8>) -> Response<Vec<u8>> {
    Response::builder()
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CONTENT_SECURITY_POLICY, POLICY)
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::REFERRER_POLICY, "no-referrer")
        .header(header::CACHE_CONTROL, "no-store")
        .header("Permissions-Policy", PERMISSIONS_POLICY)
        .header("Cross-Origin-Opener-Policy", "same-origin")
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

/// Handles one `widget-canvas:` request.
#[allow(clippy::needless_pass_by_value, reason = "signature required by Tauri")]
pub fn handle(
    ctx: UriSchemeContext<'_, tauri::Wry>,
    request: Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    if request.method() != tauri::http::Method::GET {
        responder.respond(status(StatusCode::METHOD_NOT_ALLOWED));
        return;
    }
    match parse(request.uri().path()) {
        Some(Resource::Bridge) => responder.respond(response(
            "text/javascript; charset=utf-8",
            BRIDGE.as_bytes().to_vec(),
        )),
        Some(Resource::File {
            plugin,
            widget,
            relative,
        }) => {
            let app = ctx.app_handle().clone();
            tauri::async_runtime::spawn_blocking(move || {
                let folder = app
                    .try_state::<AppState>()
                    .and_then(|state| state.plugins.as_ref()?.canvas_folder(&plugin, &widget));
                responder.respond(match folder {
                    Some(folder) => serve(&folder, &relative),
                    None => status(StatusCode::NOT_FOUND),
                });
            });
        }
        None => responder.respond(status(StatusCode::NOT_FOUND)),
    }
}

/// A file of a canvas widget's folder.
fn serve(folder: &Path, relative: &Path) -> Response<Vec<u8>> {
    let Some(file) = resolve(folder, relative) else {
        return status(StatusCode::NOT_FOUND);
    };
    let Some(kind) = content_type(&file) else {
        return status(StatusCode::FORBIDDEN);
    };
    if std::fs::metadata(&file).map_or(true, |meta| meta.len() > MAX_FILE_BYTES) {
        return status(StatusCode::PAYLOAD_TOO_LARGE);
    }
    match std::fs::read(&file) {
        Ok(bytes) if kind.starts_with("text/html") => response(
            kind,
            with_bridge(&String::from_utf8_lossy(&bytes)).into_bytes(),
        ),
        Ok(bytes) => response(kind, bytes),
        Err(_) => status(StatusCode::NOT_FOUND),
    }
}

/// A call of a canvas widget's frame, through the bridge: storage, preferences, environment,
/// `fetch` (checked against the plugin's `network` capability) or opening a web link. Only
/// placed canvas widgets of loaded plugins that are turned on may call. `params` and the
/// answer are JSON text: the frame's values pass through untouched.
#[tauri::command]
pub async fn canvas_call(
    state: State<'_, AppState>,
    instance: String,
    method: String,
    params: String,
) -> Result<String, CommandError> {
    let params: Value = serde_json::from_str(&params)
        .map_err(|error| CommandError::InvalidArgument(format!("params: {error}")))?;
    let widgets = state
        .widgets
        .as_ref()
        .ok_or_else(|| CommandError::Unsupported("Widgets are unavailable".into()))?;
    let widget = widgets
        .file()
        .find(&instance)
        .map(|(_, placed)| placed.widget.clone())
        .ok_or_else(|| CommandError::NotFound(format!("no widget {instance:?} is placed")))?;
    let (plugin, name) = parse_widget_id(&widget)
        .ok_or_else(|| CommandError::Unsupported(format!("{widget} has no frame")))?;
    let plugins = state
        .plugins
        .as_ref()
        .ok_or_else(|| CommandError::Unsupported("Plugins are unavailable".into()))?;
    let answer = plugins
        .canvas_call(&plugin, name, &method, params)
        .map_err(CommandError::Failed)?;
    Ok(answer.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(plugin: &str, widget: &str, relative: &str) -> Resource {
        Resource::File {
            plugin: PluginId::parse(plugin).expect("id"),
            widget: widget.to_owned(),
            relative: PathBuf::from(relative),
        }
    }

    #[test]
    fn paths_name_a_plugin_a_widget_and_a_plain_file() {
        assert_eq!(parse(BRIDGE_PATH), Some(Resource::Bridge));
        assert_eq!(
            parse("/acme.widgets/orbit/index.html"),
            Some(file("acme.widgets", "orbit", "index.html"))
        );
        assert_eq!(
            parse("/acme.widgets/orbit/img/star%20big.png"),
            Some(file("acme.widgets", "orbit", "img/star big.png"))
        );
        for bad in [
            "/acme.widgets/orbit/../secret.html",
            "/acme.widgets/orbit/%2e%2e/secret.html",
            "/acme.widgets/orbit//etc/passwd",
            "/acme.widgets/orbit/a\\..\\b.html",
            "/acme.widgets/orbit/",
            "/acme.widgets//index.html",
            "/Not An Id/orbit/index.html",
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn only_files_inside_the_folder_are_served() {
        let dir = tempfile::tempdir().expect("tempdir");
        let folder = dir.path().join("assets/orbit");
        std::fs::create_dir_all(&folder).expect("mkdir");
        std::fs::write(folder.join("index.html"), "<html><head></head></html>").expect("write");
        std::fs::write(folder.join("data.bin"), "x").expect("write");
        std::fs::write(dir.path().join("secret.html"), "secret").expect("write");
        assert!(resolve(&folder, Path::new("index.html")).is_some());
        assert!(resolve(&folder, Path::new("../secret.html")).is_none());
        assert!(resolve(&folder, Path::new("missing.html")).is_none());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.path().join("secret.html"), folder.join("link.html"))
                .expect("link");
            assert!(resolve(&folder, Path::new("link.html")).is_none());
        }
        assert_eq!(
            serve(&folder, Path::new("data.bin")).status(),
            StatusCode::FORBIDDEN
        );
        let page = serve(&folder, Path::new("index.html"));
        assert_eq!(page.status(), StatusCode::OK);
        let headers = page.headers();
        let policy = headers[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .expect("ascii");
        assert!(policy.contains("connect-src 'none'") && policy.contains("default-src 'none'"));
        assert!(
            !policy.contains("'unsafe-eval'") && !policy.contains("script-src 'unsafe-inline'")
        );
        assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        assert_eq!(headers[header::REFERRER_POLICY], "no-referrer");
        assert_eq!(
            String::from_utf8_lossy(page.body()),
            format!("<html><head><script src=\"{BRIDGE_PATH}\"></script></head></html>")
        );
    }

    #[test]
    fn the_bridge_comes_first() {
        let tag = format!("<script src=\"{BRIDGE_PATH}\"></script>");
        assert_eq!(
            with_bridge("<!DOCTYPE html><canvas></canvas>"),
            format!("<!DOCTYPE html>{tag}<canvas></canvas>")
        );
        assert_eq!(
            with_bridge("<HEAD lang=\"en\"><script src=a.js></script>"),
            format!("<HEAD lang=\"en\">{tag}<script src=a.js></script>")
        );
        assert_eq!(with_bridge("<p>hi"), format!("{tag}<p>hi"));
    }
}
