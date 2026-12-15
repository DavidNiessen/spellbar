//! Spellbar desktop application.
//!
//! The main process owns every privileged operation: windows, the global hotkey, the search
//! engine and platform services. The webviews only render and ask for things through the
//! typed commands in [`commands`].

mod ai;
mod alert;
mod appearance;
mod automations;
mod bar;
mod browsers;
mod canvas;
mod cli;
mod client;
mod clipboard;
mod color_picker;
mod commands;
mod context;
mod control;
mod customize;
mod desktop_widgets;
mod developer;
mod dialogs;
mod dictionary;
mod error;
mod files;
mod focus;
mod hud;
mod hyper;
mod icons;
mod ipc;
mod links;
mod media;
mod notes;
mod notifications;
mod onboarding;
mod output;
mod paths;
mod perf;
mod pim;
mod plugins;
mod portal_hotkeys;
mod privacy;
mod processes;
mod quicklinks;
mod rebrand;
mod route;
mod run;
mod scripts;
mod secrets;
mod settings;
#[cfg(unix)]
mod signals;
mod snippets;
mod state;
mod store;
mod sync;
mod text;
mod themes;
mod timers;
mod tray;
mod updates;
mod widgets;
mod window_management;
mod workflows;

use std::sync::Arc;

use tauri::Manager;

/// The program: parses the command line (SET-7), then becomes the app or asks the running
/// one. Returns the exit code.
pub fn main() -> i32 {
    client::main()
}

/// Builds and runs the Tauri application, then carries out `initial`, what this process was
/// started for.
///
/// # Panics
///
/// Panics if the Tauri runtime fails to start, which is unrecoverable.
fn run(initial: Option<cli::Invocation>) {
    route::started();
    // Before anything opens the app's folders; logged once the logger runs.
    let carried_over = carry_over_earlier_name();
    let ipc = ipc::builder();

    tauri::Builder::default()
        // Must be registered first: a second launch is forwarded to the running instance.
        // The command line usually reaches the app over the control socket instead; this
        // covers launches that could not use it.
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            match cli::parse(&args) {
                Ok(command_line) => route::handle_invocation(app, command_line.invocation),
                Err(error) => {
                    log::warn!("ignored the arguments of a second launch: {error}");
                    bar::show(app);
                }
            }
        }))
        .plugin(tauri_plugin_deep_link::init())
        .plugin(
            // Everything reaches the logger; the level in the settings file decides what is
            // kept (`log::set_max_level`), so it can change while the app runs.
            tauri_plugin_log::Builder::new()
                .level(log::LevelFilter::Trace)
                .level_for("tao", log::LevelFilter::Info)
                .level_for("wry", log::LevelFilter::Info)
                .level_for("notify", log::LevelFilter::Info)
                .build(),
        )
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_autostart::Builder::new().build())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(bar::hotkey_plugin())
        .register_asynchronous_uri_scheme_protocol(icons::SCHEME, icons::handle)
        .register_asynchronous_uri_scheme_protocol(media::SCHEME, media::handle)
        .register_asynchronous_uri_scheme_protocol(canvas::SCHEME, canvas::handle)
        .invoke_handler(ipc.invoke_handler())
        .setup(move |app| {
            carried_over.log();
            ipc.mount_events(app)?;

            // No Dock icon and no app switcher entry: the bar is summoned with the hotkey.
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            // On Wayland the desktop portal binds hotkeys; decided before anything registers
            // one (item hotkeys, with the app state; the bar's, with the settings).
            portal_hotkeys::start(app.handle());
            // Decided before the app state creates the database, which marks a computer
            // that used Spellbar before onboarding existed.
            let onboard = onboarding::due_at_start(app.handle());
            // Before the timers, which may report one that ended while the app was closed.
            notifications::init(app.handle());
            // Before the settings file is read: it may hold values for this computer.
            spellbar_builtins::general::set_machine(&sync::host_name());
            let state = state::AppState::initialize(app.handle())?;
            app.manage(state);
            match sync::SyncRuntime::start(app.handle()) {
                Ok(runtime) => {
                    app.manage(sync::ipc::SyncHandle(runtime));
                }
                Err(error) => log::error!("sync and backups are unavailable: {error}"),
            }
            // Before the bar, whose first paint uses the theme file.
            app.manage(themes::ThemesRuntime::start(app.handle())?);
            // After the app state, whose settings say whether to check in the background.
            updates::init(app.handle());

            bar::create(app.handle())?;
            hud::create(app.handle())?;
            // Desktop widgets and the dock, as the widgets file left them.
            desktop_widgets::sync(app.handle());
            // Registers the bar's hotkey, shows the tray icon and applies the rest of the
            // settings file; from then on every change to it.
            settings::apply(app.handle());
            app.state::<state::AppState>()
                .settings_runtime()
                .listen(app.handle());

            let endpoint = control::Endpoint::for_current_user();
            let handler = Arc::new(route::AppHandler::new(app.handle().clone()));
            if let Err(error) = control::serve(&endpoint, handler) {
                log::error!("the command line cannot reach the app at {endpoint}: {error}");
            }
            deep_links(app.handle());
            #[cfg(unix)]
            signals::quit_on_signals(app.handle());

            if onboard {
                let handle = app.handle().clone();
                std::thread::spawn(move || onboarding::open(&handle));
            }
            match initial {
                None | Some(cli::Invocation::Launch) => {}
                Some(invocation) => route::handle_invocation(app.handle(), invocation),
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("failed to start the Tauri application")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                // The hyper key's key goes back to what it was.
                hyper::stop(app);
            }
        });
}

/// Carries over the folders, keys and login item an earlier name of the app left (see
/// [`rebrand`]).
fn carry_over_earlier_name() -> rebrand::Report {
    let Some(dirs) = rebrand::BaseDirs::of_user() else {
        return rebrand::Report::default();
    };
    rebrand::carry_over(&rebrand::Environment {
        dirs,
        keychain: &rebrand::OsKeychain,
        login_items: &rebrand::OsLoginItems,
        database_file: state::DATABASE_FILE,
    })
}

/// Receives `spellbar://` links (SET-6). Linux and Windows start the program with the link as
/// its argument, which reaches the running app like any command line; macOS sends it to the
/// running app, through the deep link plugin. Installers register the scheme, and those of
/// earlier names that links may still use ([`spellbar_core::brand::LINK_ALIASES`]);
/// development builds and `AppImage` bundles, which nothing installs, register them when
/// they start.
fn deep_links(app: &tauri::AppHandle) {
    use tauri_plugin_deep_link::DeepLinkExt;

    #[cfg(any(target_os = "linux", windows))]
    {
        #[cfg(target_os = "linux")]
        let unregistered = cfg!(debug_assertions) || app.env().appimage.is_some();
        #[cfg(windows)]
        let unregistered = cfg!(debug_assertions);
        // Every scheme of `tauri.conf.json`: the app's and the aliases of earlier names.
        if unregistered && let Err(error) = app.deep_link().register_all() {
            log::warn!("could not register {}:// links: {error}", links::SCHEME);
        }
    }

    #[cfg(target_os = "macos")]
    {
        let handle = app.clone();
        app.deep_link().on_open_url(move |event| {
            for url in event.urls() {
                let request =
                    links::parse(url.as_str()).unwrap_or_else(|error| links::Request::Invalid {
                        reason: error.to_string(),
                    });
                route::handle_in_background(&handle, request, links::Origin::Link);
            }
        });
    }
    #[cfg(not(target_os = "macos"))]
    let _ = app.deep_link();
}
