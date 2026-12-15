//! Typed IPC between the main process and the webviews.
//!
//! Commands and events are collected here so `tauri-specta` can generate the TypeScript
//! bindings in `src/ipc/bindings.gen.ts`. Debug builds regenerate the file on start; the
//! `bindings_are_up_to_date` test fails when it is stale.

use serde::{Deserialize, Serialize};
use spellbar_core::{Confirmation, Icon, SearchResponse, ToastStyle, ViewHandle, ViewId};
use tauri_specta::{Builder, Event, collect_commands, collect_events};

use crate::ai::ipc::{
    self as ai, AiChanged, AiDownloadProgress, ChatStream, ChatsChanged, ShowChat,
};
use crate::alert::AlertsChanged;
use crate::canvas;
use crate::color_picker::PickerStarted;
use crate::commands;
use crate::desktop_widgets;
use crate::onboarding::{BarHotkeyPressed, ipc as onboarding};
use crate::plugins::{self, PluginQuestion};
use crate::privacy;
use crate::settings::{CommandsChanged, SettingsChanged, ShowSettingsPage, ipc as settings};
use crate::store::{self, StoreChanged, StoreTargetChanged};
use crate::themes::{self, ThemesChanged};
use crate::updates::{self, UpdateChanged};
use crate::widgets::{self, CustomizeWidgets, WidgetsChanged};

/// The bar became visible. The UI plays the show animation.
#[derive(Debug, Clone, Default, Serialize, specta::Type, Event)]
pub struct BarShown {
    /// A view the bar opens with instead of root search, such as the arguments of a snippet
    /// whose keyword was typed in another application.
    pub view: Option<PresentedView>,
    /// A root search the bar opens with, from a link, the command line or an item hotkey
    /// whose command needs input.
    pub search: Option<PresentedSearch>,
    /// The bar was hidden longer than the pop-to-root delay: start over at root search with
    /// an empty query (BAR-10). Never set with `view` or `search`, which replace what the bar
    /// showed anyway.
    pub reset: bool,
}

/// A root search the main process opened the bar with. It replaces whatever the bar showed.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct PresentedSearch {
    /// The search text.
    pub query: String,
    /// One item shown alone instead of the results for `query`, such as one a link asked to
    /// run that needs input or confirmation first.
    pub item: Option<PresentedItem>,
}

/// An item shown alone at root search, selected, with its arguments filled in.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PresentedItem {
    /// The item, alone in its section.
    pub results: SearchResponse,
    /// Values of its argument fields, one per argument.
    pub arguments: Vec<String>,
    /// The argument field to focus, because it is required and empty.
    pub focus: Option<u32>,
    /// A question to ask before running the item's primary action.
    pub confirmation: Option<PendingConfirmation>,
}

/// A question asked before running an item that a link or the command line opened.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PendingConfirmation {
    /// The question.
    pub confirmation: Confirmation,
    /// `true`: the action asked it, so agreeing runs the action confirmed. `false`: a link
    /// asks first, and the action then runs as if started in the bar, with any confirmation
    /// of its own.
    pub from_action: bool,
}

/// A view the main process opened for the bar to show on its own.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct PresentedView {
    /// The open view.
    pub view: ViewHandle,
    /// Icon shown next to its title.
    pub icon: Icon,
}

/// The bar was hidden, by the user or because it lost focus.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, Event)]
pub struct BarHidden;

/// Show a short confirmation in the HUD window.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, Event)]
pub struct HudMessage {
    /// Text to show, such as "Copied to Clipboard".
    pub message: String,
    /// Whether the message reports a failure rather than a confirmation.
    pub failed: bool,
}

/// An open view changed on its own, such as the output of a running script. The bar fetches
/// it again with `view_search` if the view is still on its stack.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct ViewChanged {
    /// The view.
    pub view_id: ViewId,
}

/// An open view shows a toast, or hides it (`toast` `null`), after the action that started it
/// returned, such as a plugin's `toast.style = Success` at the end of a slow request. The
/// bar shows it if the view is on its stack.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct ViewToast {
    /// The view.
    pub view_id: ViewId,
    /// What to show.
    pub toast: Option<ToastMessage>,
}

/// A toast's look and text.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ToastMessage {
    /// Success or failure.
    pub style: ToastStyle,
    /// The message.
    pub message: String,
}

/// Open views that cannot be shown any more, because the plugin that rendered them was
/// reloaded during development. The bar goes back to the view below the first of them, or to
/// root search, and shows the toast.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct ViewsClosed {
    /// The views.
    pub views: Vec<ViewId>,
    /// How the toast looks.
    pub style: ToastStyle,
    /// What the toast says.
    pub message: String,
}

/// Root search results changed on their own, such as the output an inline script command
/// shows. The bar searches again if it shows root search.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, Event)]
pub struct ResultsChanged;

/// Path of the generated bindings, relative to the `src-tauri` directory.
pub const BINDINGS_PATH: &str = "../src/ipc/bindings.gen.ts";

/// Builds the IPC description: every command and event the UI may use.
#[expect(
    clippy::too_many_lines,
    reason = "a list: one line per command and event"
)]
pub fn builder() -> Builder<tauri::Wry> {
    let builder = Builder::<tauri::Wry>::new()
        .commands(collect_commands![
            commands::search,
            commands::scopes,
            commands::complete_scope,
            commands::open_scope,
            commands::empty_state,
            commands::run_action,
            commands::remembered_arguments,
            commands::view_search,
            commands::view_action,
            commands::view_dropdown,
            commands::view_select,
            commands::view_load_more,
            commands::pick_files,
            commands::close_view,
            commands::close_all_views,
            commands::open_url,
            commands::emoji_probes,
            commands::set_emoji_support,
            commands::reset_ranking,
            commands::hide_bar,
            commands::set_bar_expanded,
            commands::search_history,
            crate::hyper::hyper_key_status,
            commands::bar_state,
            crate::perf::perf_enabled,
            crate::perf::perf_mark,
            commands::hud_done,
            commands::picker_state,
            commands::picker_done,
            commands::alert_state,
            commands::alert_dismiss,
            commands::alert_perform,
            settings::open_settings,
            settings::settings_state,
            settings::remove_setting_override,
            settings::hotkey_support,
            settings::configure_desktop_hotkeys,
            settings::update_setting,
            settings::command_list,
            settings::set_command_alias,
            settings::set_command_hotkey,
            settings::set_command_enabled,
            settings::set_command_launch,
            settings::quick_key_suggestions,
            settings::dismiss_quick_key,
            settings::fallback_list,
            settings::clipboard_status,
            settings::clear_clipboard_history,
            settings::installed_apps,
            settings::file_index_status,
            settings::developer_tools,
            settings::browser_sources,
            settings::readable_browsers,
            settings::pim_status,
            settings::request_pim_access,
            settings::rebuild_file_index,
            settings::rebuild_content_index,
            settings::file_ignore_rules,
            settings::save_file_ignore_rules,
            settings::pick_folder,
            settings::library_summary,
            crate::settings::library::snippets_document,
            crate::settings::library::snippets_save,
            crate::settings::library::snippets_delete,
            crate::settings::library::snippets_save_source,
            crate::settings::library::quicklinks_document,
            crate::settings::library::quicklinks_save,
            crate::settings::library::quicklinks_delete,
            crate::settings::library::quicklinks_save_source,
            settings::add_script_folder,
            settings::remove_script_folder,
            settings::open_config_file,
            settings::copy_text,
            settings::reset_all_ranking,
            settings::app_info,
            updates::update_state,
            updates::update_check,
            updates::update_install,
            updates::update_restart,
            onboarding::system_access,
            onboarding::request_permission,
            onboarding::check_bar_hotkey,
            onboarding::listen_for_bar_hotkey,
            onboarding::open_onboarding,
            onboarding::finish_onboarding,
            plugins::answer_plugin_question,
            plugins::extension_list,
            plugins::save_extension_preferences,
            plugins::set_extension_capability,
            privacy::privacy_overview,
            privacy::privacy_audit,
            privacy::export_privacy_audit,
            privacy::clear_plugin_data,
            privacy::forget_plugin_approvals,
            privacy::set_plugin_enabled,
            privacy::clear_data_store,
            store::store_catalogue,
            store::store_detail,
            store::store_add_marketplace,
            store::store_remove_marketplace,
            store::store_refresh,
            store::store_set_auto_update,
            store::store_prepare,
            store::store_prepare_direct,
            store::store_prepare_update,
            store::store_cancel,
            store::store_install,
            store::store_uninstall,
            store::store_installed,
            store::store_take_target,
            store::themes::store_theme_detail,
            store::themes::store_install_theme,
            store::themes::store_uninstall_theme,
            store::themes::store_installed_themes,
            themes::themes_list,
            themes::themes_source,
            themes::themes_save,
            themes::themes_delete,
            themes::themes_import,
            themes::themes_export,
            themes::themes_prepare_submission,
            themes::themes_pick_color,
            widgets::widget_row,
            widgets::widget_contents,
            widgets::set_widget_row,
            widgets::refresh_widget,
            widgets::widget_action,
            canvas::canvas_call,
            desktop_widgets::desktop_widget,
            desktop_widgets::update_desktop_widget,
            desktop_widgets::drag_desktop_widget,
            desktop_widgets::copy_widget_to,
            desktop_widgets::remove_widget,
            desktop_widgets::dock_state,
            desktop_widgets::update_dock,
            desktop_widgets::dock_reveal,
            ai::ai_state,
            ai::ai_download_model,
            ai::ai_cancel_download,
            ai::ai_delete_model,
            ai::ai_refresh_manifest,
            ai::ai_unload,
            ai::ai_add_command,
            ai::ai_update_command,
            ai::ai_remove_command,
            ai::ai_set_tool_policy,
            crate::ai::providers::ai_providers,
            crate::ai::providers::ai_save_provider,
            crate::ai::providers::ai_remove_provider,
            crate::ai::providers::ai_choose_provider,
            crate::ai::providers::ai_provider_models,
            crate::ai::mcp::mcp_state,
            crate::ai::mcp::mcp_save_server,
            crate::ai::mcp::mcp_remove_server,
            crate::ai::mcp::mcp_set_server_enabled,
            crate::ai::mcp::mcp_reconnect,
            crate::ai::mcp::mcp_set_local_server,
            crate::ai::mcp::mcp_set_client,
            crate::ai::mcp::mcp_copy_token,
            ai::open_chat,
            ai::chat_take_target,
            ai::chat_provider,
            ai::chat_unavailable,
            crate::ai::presets::chat_presets,
            crate::ai::presets::chat_set_preset,
            crate::ai::presets::ai_presets,
            crate::ai::presets::ai_save_preset,
            crate::ai::presets::ai_remove_preset,
            crate::ai::presets::ai_share_preset,
            crate::ai::presets::ai_import_preset,
            ai::chat_list,
            ai::chat_get,
            ai::chat_send,
            ai::chat_regenerate,
            ai::chat_stop,
            ai::chat_tool_decide,
            ai::chat_rename,
            ai::chat_set_system_prompt,
            ai::chat_delete,
            ai::chat_clear_all,
            ai::chat_clipboard,
            ai::chat_copy,
            crate::ai::translator::translator_take_target,
            crate::ai::translator::translator_state,
            crate::ai::translator::translator_translate,
            crate::ai::translator::translator_stop,
            crate::ai::translator::translator_set_target,
            crate::ai::translator::translator_copy,
            crate::ai::translator::translator_paste,
            crate::ai::translator::translator_clipboard,
            crate::workflows::workflows_take_target,
            crate::workflows::workflows_list,
            crate::workflows::workflows_meta,
            crate::workflows::workflows_get,
            crate::workflows::workflows_check,
            crate::workflows::workflows_save,
            crate::workflows::workflows_save_source,
            crate::workflows::workflows_create,
            crate::workflows::workflows_delete,
            crate::workflows::workflows_set_enabled,
            crate::workflows::workflows_stop,
            crate::workflows::workflows_test,
            crate::workflows::workflows_stop_test,
            crate::workflows::workflows_history,
            crate::workflows::workflows_clear_history,
            crate::workflows::workflows_reveal,
            crate::notes::notes_take_target,
            crate::notes::notes_list,
            crate::notes::notes_search,
            crate::notes::notes_get,
            crate::notes::notes_save,
            crate::notes::notes_create,
            crate::notes::notes_daily,
            crate::notes::notes_trash,
            crate::notes::notes_set_pinned,
            crate::notes::notes_showing,
            crate::notes::notes_open_window,
            crate::notes::notes_copy,
            crate::notes::notes_export,
            crate::notes::notes_reveal,
            crate::notes::notes_folder,
            crate::focus::focus_state,
            crate::focus::focus_toggle_pause,
            crate::focus::focus_extend,
            crate::focus::focus_end,
            crate::focus::focus_allow_app,
            crate::focus::focus_quit_app,
            crate::focus::focus_bar_drag,
            crate::focus::focus_bar_resize,
            crate::focus::focus_presets,
            crate::window_management::window_layouts,
            crate::window_management::window_save_command,
            crate::window_management::window_remove_command,
            crate::window_management::window_save_layout,
            crate::window_management::window_remove_layout,
            crate::window_management::window_capture_layout,
            crate::focus::focus_save_preset,
            crate::focus::focus_remove_preset,
            crate::sync::ipc::sync_state,
            crate::sync::ipc::sync_set_settings,
            crate::sync::ipc::sync_move_preview,
            crate::sync::ipc::sync_move,
            crate::sync::ipc::sync_git_connect,
            crate::sync::ipc::sync_git_now,
            crate::sync::ipc::sync_git_set_token,
            crate::sync::ipc::sync_resolve_copy,
            crate::sync::ipc::sync_pick_export,
            crate::sync::ipc::sync_pick_import,
            crate::sync::ipc::sync_export,
            crate::sync::ipc::sync_import_preview,
            crate::sync::ipc::sync_import,
            crate::sync::ipc::backup_now,
            crate::sync::ipc::backup_preview,
            crate::sync::ipc::backup_restore,
            crate::sync::ipc::backup_delete,
            crate::sync::ipc::backup_reveal,
            crate::sync::ipc::settings_pin_table,
            crate::sync::ipc::pack_preview,
            crate::sync::ipc::pack_update_preview,
            crate::sync::ipc::pack_install,
            crate::sync::ipc::pack_removal,
            crate::sync::ipc::pack_remove,
            crate::sync::ipc::pack_set_auto_update,
            crate::sync::ipc::pack_check,
            crate::sync::ipc::pack_local_items,
            crate::sync::ipc::pack_export,
        ])
        .events(collect_events![
            BarShown,
            BarHidden,
            HudMessage,
            ViewChanged,
            ViewToast,
            ViewsClosed,
            ResultsChanged,
            SettingsChanged,
            CommandsChanged,
            ShowSettingsPage,
            PickerStarted,
            AlertsChanged,
            BarHotkeyPressed,
            PluginQuestion,
            StoreTargetChanged,
            StoreChanged,
            WidgetsChanged,
            CustomizeWidgets,
            AiChanged,
            AiDownloadProgress,
            ChatStream,
            ChatsChanged,
            ShowChat,
            crate::ai::translator::TranslatorStream,
            crate::ai::translator::ShowTranslator,
            crate::workflows::WorkflowsChanged,
            crate::workflows::ShowWorkflow,
            crate::workflows::WorkflowTestEvent,
            crate::notes::NotesChanged,
            crate::notes::ShowNote,
            crate::focus::FocusChanged,
            crate::focus::FocusNudge,
            ThemesChanged,
            crate::appearance::ThemePreview,
            UpdateChanged,
            crate::sync::SyncChanged
        ]);

    #[cfg(debug_assertions)]
    if let Err(error) = export(&builder, BINDINGS_PATH) {
        log::warn!("could not export TypeScript bindings: {error}");
    }

    builder
}

/// Writes the TypeScript bindings to `path`.
pub fn export(builder: &Builder<tauri::Wry>, path: &str) -> Result<(), Box<dyn std::error::Error>> {
    builder.export(
        specta_typescript::Typescript::default()
            .header("// Generated by tauri-specta from the Rust commands. Do not edit.\n"),
        path,
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bindings_are_up_to_date() {
        let manifest_dir = env!("CARGO_MANIFEST_DIR");
        let committed = std::path::Path::new(manifest_dir).join(BINDINGS_PATH);
        if std::env::var_os("SPELLBAR_UPDATE_BINDINGS").is_some() {
            export(&builder(), committed.to_str().expect("path is UTF-8"))
                .expect("export bindings");
            return;
        }
        let fresh =
            std::env::temp_dir().join(format!("spellbar-bindings-{}.ts", std::process::id()));
        export(&builder(), fresh.to_str().expect("temp path is UTF-8")).expect("export bindings");

        let expected = std::fs::read_to_string(&fresh).expect("read fresh bindings");
        let actual = std::fs::read_to_string(&committed).unwrap_or_default();
        let _ = std::fs::remove_file(&fresh);
        assert!(
            expected == actual,
            "{} is out of date: run the app in development mode (`pnpm dev`) or \
             `cargo test -p spellbar-desktop` with SPELLBAR_UPDATE_BINDINGS=1, then commit it",
            committed.display()
        );
    }
}
