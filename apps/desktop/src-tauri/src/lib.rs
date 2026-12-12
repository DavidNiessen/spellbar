//! Glinto desktop application.
//!
//! The main process owns every privileged operation: windows, the global hotkey, the search
//! engine and platform services. The webviews only render and ask for things through the
//! typed commands in [`commands`].

mod bar;
mod clipboard;
mod commands;
mod customize;
mod dialogs;
mod error;
mod files;
mod hud;
mod icons;
mod ipc;
mod media;
mod output;
mod quicklinks;
mod scripts;
mod snippets;
mod state;
mod tray;
mod window_management;

use tauri::Manager;

/// Command line flag that toggles the bar of an already running instance. Bound to a key in
/// the compositor, it is the hotkey fallback on Wayland, where apps can't grab keys globally.
pub const TOGGLE_FLAG: &str = "--toggle";

/// Builds and runs the Tauri application.
///
/// # Panics
///
/// Panics if the Tauri runtime fails to start, which is unrecoverable.
pub fn run() {
    let ipc = ipc::builder();

    tauri::Builder::default()
        // Must be registered first: a second launch is forwarded to the running instance.
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if args.iter().any(|arg| arg == TOGGLE_FLAG) {
                bar::toggle(app);
            } else {
                bar::show(app);
            }
        }))
        .plugin(
            tauri_plugin_log::Builder::new()
                .level(if cfg!(debug_assertions) {
                    log::LevelFilter::Debug
                } else {
                    log::LevelFilter::Info
                })
                .build(),
        )
        .plugin(tauri_plugin_dialog::init())
        .plugin(bar::hotkey_plugin())
        .register_asynchronous_uri_scheme_protocol(icons::SCHEME, icons::handle)
        .register_asynchronous_uri_scheme_protocol(media::SCHEME, media::handle)
        .invoke_handler(ipc.invoke_handler())
        .setup(move |app| {
            ipc.mount_events(app)?;

            // No Dock icon and no app switcher entry: the bar is summoned with the hotkey.
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            let state = state::AppState::initialize(app.handle())?;
            app.manage(state);

            bar::create(app.handle())?;
            hud::create(app.handle())?;
            tray::create(app.handle())?;
            bar::register_default_hotkey(app.handle());

            if std::env::args().any(|arg| arg == TOGGLE_FLAG) {
                bar::show(app.handle());
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("failed to start the Tauri application");
}
