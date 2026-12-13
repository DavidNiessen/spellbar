//! Windows: Start menu shortcuts and packaged apps, launched through the shell.
//!
//! Desktop apps come from the `.lnk` files in the per-user and all-users Start menu folders
//! (resolved with `IShellLinkW`, clutter such as uninstallers filtered out). Packaged apps
//! (MSIX/UWP) have no shortcuts; they are read from the shell's Apps folder
//! (`FOLDERID_AppsFolder`), whose items are named by their `AppUserModelID`.
//!
//! Launching opens the shortcut with `ShellExecuteExW` (verb `runas` to elevate), so the
//! shortcut's own arguments, working folder and compatibility settings apply. Extra arguments
//! or a working folder resolve the shortcut first; environment variables need
//! `CreateProcessW`. Packaged apps are started with
//! `IApplicationActivationManager::ActivateApplication`.

use std::ffi::{OsStr, OsString, c_void};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{CloseHandle, PROPERTYKEY, SIZE};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDIBits, GetObjectW, HBITMAP, HGDIOBJ,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IDataObject, IPersistFile,
    STGM_READ,
};
use windows::Win32::System::Threading::{
    CREATE_DEFAULT_ERROR_MODE, CREATE_NEW_CONSOLE, CREATE_NEW_PROCESS_GROUP,
    CREATE_UNICODE_ENVIRONMENT, CreateProcessW, PROCESS_INFORMATION, STARTUPINFOW,
};
use windows::Win32::UI::Shell::PropertiesSystem::PSGetPropertyKeyFromName;
use windows::Win32::UI::Shell::{
    AO_NONE, ASSOC_FILTER_NONE, ASSOCF_INIT_IGNOREUNKNOWN, ASSOCF_NOTRUNCATE, ASSOCSTR,
    ASSOCSTR_APPID, ASSOCSTR_EXECUTABLE, ApplicationActivationManager, AssocQueryStringW,
    BHID_DataObject, BHID_EnumItems, FOLDERID_AppsFolder, IApplicationActivationManager,
    IAssocHandler, IEnumShellItems, IShellItem, IShellItem2, IShellItemArray,
    IShellItemImageFactory, IShellLinkW, KF_FLAG_DEFAULT, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC,
    SHAssocEnumHandlers, SHCreateItemFromParsingName, SHCreateShellItemArrayFromShellItem,
    SHELLEXECUTEINFOW, SHGetKnownFolderItem, SIGDN, SIGDN_NORMALDISPLAY,
    SIGDN_PARENTRELATIVEPARSING, SIIGBF_ICONONLY, ShellExecuteExW, ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, Interface, PCWSTR, PWSTR};

use super::cmdline::{append, join_args};
use super::shortcut_filter::is_noise;
use super::{
    AppEntry, AppId, AppKind, Candidate, FileHandlers, IconRef, LaunchOptions, OpenTarget, icon,
};
use crate::{Error, Result};

/// Folder levels below a Start menu folder that may contain shortcuts.
const MAX_DEPTH: usize = 4;

/// Buffer size for paths and arguments read from shortcuts.
const BUFFER_LEN: usize = 32 * 1024;

/// Initializes COM on the current thread for the guard's lifetime.
pub(crate) struct ComGuard {
    initialized: bool,
}

impl ComGuard {
    pub(crate) fn new() -> Self {
        // SAFETY: plain COM initialization; balanced by `Drop` when it succeeded.
        let result =
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        // RPC_E_CHANGED_MODE means the thread already uses another apartment, which works for
        // these calls too; it must not be balanced with CoUninitialize.
        Self {
            initialized: result.is_ok(),
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.initialized {
            // SAFETY: balances the successful CoInitializeEx in `new` on the same thread.
            unsafe { CoUninitialize() };
        }
    }
}

pub(crate) fn app_dirs() -> Vec<PathBuf> {
    let start_menu = |var: &str| {
        std::env::var_os(var)
            .filter(|v| !v.is_empty())
            .map(|base| PathBuf::from(base).join(r"Microsoft\Windows\Start Menu\Programs"))
    };
    start_menu("APPDATA")
        .into_iter()
        .chain(start_menu("ProgramData"))
        .collect()
}

#[expect(clippy::unnecessary_wraps, reason = "same signature on every platform")]
pub(crate) fn discover() -> Result<Vec<Candidate>> {
    let _com = ComGuard::new();
    let mut out = Vec::new();
    for dir in app_dirs() {
        let mut shortcuts = Vec::new();
        collect_shortcuts(&dir, 0, &mut shortcuts);
        shortcuts.sort();
        for path in shortcuts {
            match read_shortcut(&path) {
                Ok(Some(candidate)) => out.push(candidate),
                Ok(None) => {}
                Err(err) => log::debug!("skipping {}: {err}", path.display()),
            }
        }
    }
    match packaged_apps() {
        Ok(apps) => out.extend(apps),
        Err(err) => log::warn!("cannot list packaged apps: {err}"),
    }
    Ok(out)
}

fn collect_shortcuts(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            if depth < MAX_DEPTH {
                collect_shortcuts(&path, depth + 1, out);
            }
        } else if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
        {
            out.push(path);
        }
    }
}

/// The parts of a shortcut needed for listing and launching.
pub(crate) struct Shortcut {
    pub(crate) target: String,
    arguments: String,
    working_dir: String,
    description: String,
}

pub(crate) fn resolve_shortcut(path: &Path) -> Result<Shortcut> {
    let os_error = |err: windows::core::Error| Error::os("IShellLinkW", err);
    // SAFETY: standard COM calls on interfaces created here; buffers outlive the calls.
    unsafe {
        let link: IShellLinkW =
            CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(os_error)?;
        let file: IPersistFile = link.cast().map_err(os_error)?;
        file.Load(&HSTRING::from(path.as_os_str()), STGM_READ)
            .map_err(os_error)?;
        let mut buffer = vec![0u16; BUFFER_LEN];
        let mut read = |f: &dyn Fn(&mut [u16]) -> windows::core::Result<()>| {
            buffer.fill(0);
            f(&mut buffer)
                .map(|()| from_wide_buffer(&buffer))
                .unwrap_or_default()
        };
        Ok(Shortcut {
            target: read(&|b| link.GetPath(b, std::ptr::null_mut(), 0)),
            arguments: read(&|b| link.GetArguments(b)),
            working_dir: read(&|b| link.GetWorkingDirectory(b)),
            description: read(&|b| link.GetDescription(b)),
        })
    }
}

fn read_shortcut(path: &Path) -> Result<Option<Candidate>> {
    let shortcut = resolve_shortcut(path)?;
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    // The shell's display name honours desktop.ini localization of system shortcuts.
    let name = shell_item(path.as_os_str())
        .and_then(|item| display_name(&item, SIGDN_NORMALDISPLAY))
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| stem.clone());
    let target = Some(shortcut.target.as_str()).filter(|t| !t.is_empty());
    if is_noise(&name, target) || is_noise(&stem, None) {
        return Ok(None);
    }
    let mut keywords = vec![stem];
    if let Some(exe) = target.and_then(|t| Path::new(t).file_stem()) {
        keywords.push(exe.to_string_lossy().into_owned());
    }
    let description = Some(shortcut.description.trim().to_owned())
        .filter(|d| !d.is_empty() && !d.starts_with('@') && *d != name);
    let dedupe_key = target.map(|t| {
        format!("{} {}", t, shortcut.arguments.trim())
            .trim()
            .to_lowercase()
    });
    let mut entry = AppEntry {
        id: AppId::new(path.to_string_lossy()),
        name,
        keywords,
        path: path.to_path_buf(),
        kind: AppKind::Shortcut,
        description,
        icon: IconRef::System(path.to_path_buf()),
    };
    super::normalize_keywords(&mut entry);
    Ok(Some(Candidate::new(entry, dedupe_key)))
}

/// Lists packaged apps (`AppUserModelID`s of the form `Family!App`) from the Apps folder.
fn packaged_apps() -> Result<Vec<Candidate>> {
    let os_error = |err: windows::core::Error| Error::os("Apps folder", err);
    let install_path_key = property_key("System.AppUserModel.PackageInstallPath");
    let mut out = Vec::new();
    // SAFETY: standard COM calls on interfaces owned by this function.
    unsafe {
        let folder: IShellItem =
            SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None).map_err(os_error)?;
        let items: IEnumShellItems = folder
            .BindToHandler(None, &BHID_EnumItems)
            .map_err(os_error)?;
        loop {
            let mut batch: [Option<IShellItem>; 1] = [None];
            let mut fetched = 0u32;
            if items.Next(&mut batch, Some(&raw mut fetched)).is_err() || fetched == 0 {
                break;
            }
            let Some(item) = batch[0].take() else { break };
            let Some(aumid) = display_name(&item, SIGDN_PARENTRELATIVEPARSING) else {
                continue;
            };
            if !aumid.contains('!') {
                continue; // Desktop apps are covered by their Start menu shortcuts.
            }
            let Some(name) =
                display_name(&item, SIGDN_NORMALDISPLAY).filter(|n| !n.trim().is_empty())
            else {
                continue;
            };
            let parsing_name = PathBuf::from(format!(r"shell:AppsFolder\{aumid}"));
            let path = install_path_key
                .and_then(|key| item_string(&item, &key))
                .map(PathBuf::from)
                .filter(|p| p.is_dir())
                .unwrap_or_else(|| parsing_name.clone());
            let entry = AppEntry {
                id: AppId::new(aumid),
                name,
                keywords: Vec::new(),
                path,
                kind: AppKind::Packaged,
                description: None,
                icon: IconRef::System(parsing_name),
            };
            out.push(Candidate::new(entry, None));
        }
    }
    Ok(out)
}

/// Looks up a property key by its canonical name, if the system knows it.
fn property_key(name: &str) -> Option<PROPERTYKEY> {
    let mut key = PROPERTYKEY::default();
    // SAFETY: `key` is a valid out pointer.
    unsafe { PSGetPropertyKeyFromName(&HSTRING::from(name), &raw mut key) }.ok()?;
    Some(key)
}

fn shell_item(parsing_name: &OsStr) -> Option<IShellItem> {
    // SAFETY: the HSTRING outlives the call.
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(parsing_name), None) }.ok()
}

fn display_name(item: &IShellItem, kind: SIGDN) -> Option<String> {
    // SAFETY: the returned string is owned by us and freed by `take_co_string`.
    unsafe { item.GetDisplayName(kind) }
        .ok()
        .map(take_co_string)
}

fn item_string(item: &IShellItem, key: &PROPERTYKEY) -> Option<String> {
    let item: IShellItem2 = item.cast().ok()?;
    // SAFETY: the key pointer is valid; the returned string is freed by `take_co_string`.
    let value = unsafe { item.GetString(key) }.ok()?;
    Some(take_co_string(value)).filter(|s| !s.is_empty())
}

/// Converts a CoTaskMem-allocated string and frees it.
fn take_co_string(value: PWSTR) -> String {
    if value.is_null() {
        return String::new();
    }
    // SAFETY: `value` is a valid, NUL-terminated string allocated with CoTaskMemAlloc.
    unsafe {
        let text = OsString::from_wide(value.as_wide())
            .to_string_lossy()
            .into_owned();
        CoTaskMemFree(Some(value.0 as *const c_void));
        text
    }
}

fn from_wide_buffer(buffer: &[u16]) -> String {
    let len = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    OsString::from_wide(&buffer[..len])
        .to_string_lossy()
        .into_owned()
}

fn to_wide(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain(std::iter::once(0)).collect()
}

/// A file type handler from `SHAssocEnumHandlers`.
struct Handler {
    /// What `IAssocHandler::GetName` returns: the program's path, or for some handlers
    /// another identifier.
    name: String,
    /// The name to show.
    ui_name: String,
    recommended: bool,
    /// The handler itself, to invoke.
    object: IAssocHandler,
}

/// The extension of a file as the association functions take it (`.txt`), or `None` for
/// folders and files without one.
fn association_key(path: &Path) -> Option<HSTRING> {
    if path.is_dir() {
        return None;
    }
    let extension = path.extension().filter(|e| !e.is_empty())?;
    let mut key = OsString::from(".");
    key.push(extension);
    Some(HSTRING::from(key.as_os_str()))
}

/// Every handler registered for `key`, recommended ones first.
fn enum_handlers(key: &HSTRING) -> Result<Vec<Handler>> {
    let mut out = Vec::new();
    // SAFETY: standard COM calls; strings returned by the handlers are freed by
    // `take_co_string`.
    unsafe {
        let handlers = SHAssocEnumHandlers(key, ASSOC_FILTER_NONE)
            .map_err(|err| Error::os("SHAssocEnumHandlers", err))?;
        loop {
            let mut slot: [Option<IAssocHandler>; 1] = [None];
            let mut fetched = 0u32;
            if handlers.Next(&mut slot, Some(&raw mut fetched)).is_err() || fetched == 0 {
                break;
            }
            let Some(handler) = slot[0].take() else {
                break;
            };
            let name = handler.GetName().map(take_co_string).unwrap_or_default();
            if name.is_empty() {
                continue;
            }
            let ui_name = handler
                .GetUIName()
                .map(take_co_string)
                .ok()
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| {
                    Path::new(&name)
                        .file_stem()
                        .map_or_else(|| name.clone(), |s| s.to_string_lossy().into_owned())
                });
            out.push(Handler {
                recommended: handler.IsRecommended().is_ok(),
                name,
                ui_name,
                object: handler,
            });
        }
    }
    // A stable sort keeps the shell's order within each group.
    out.sort_by_key(|handler| !handler.recommended);
    Ok(out)
}

/// A string from `AssocQueryStringW` for `key`, if the association has one.
fn assoc_string(key: &HSTRING, kind: ASSOCSTR) -> Option<String> {
    let mut buffer = vec![0u16; BUFFER_LEN];
    let mut len = u32::try_from(buffer.len()).unwrap_or(u32::MAX);
    // SAFETY: `buffer` holds `len` characters and outlives the call.
    let result = unsafe {
        AssocQueryStringW(
            ASSOCF_INIT_IGNOREUNKNOWN | ASSOCF_NOTRUNCATE,
            kind,
            key,
            PCWSTR::null(),
            Some(PWSTR(buffer.as_mut_ptr())),
            &raw mut len,
        )
    };
    result
        .is_ok()
        .then(|| from_wide_buffer(&buffer))
        .filter(|s| !s.is_empty())
}

/// The handlers the shell offers for a file's extension. Each is matched to a Start menu
/// shortcut by its target, or to a packaged app by its install folder or name; handlers
/// without a match become [`AppKind::FileHandler`] entries that open files through the
/// handler itself.
pub(crate) fn handlers_for(path: &Path, installed: &[AppEntry]) -> Result<FileHandlers> {
    let _com = ComGuard::new();
    let Some(key) = association_key(path) else {
        return Ok(FileHandlers::default());
    };
    let handlers = enum_handlers(&key)?;
    if handlers.is_empty() {
        return Ok(FileHandlers::default());
    }
    let defaults: Vec<String> = [ASSOCSTR_EXECUTABLE, ASSOCSTR_APPID]
        .into_iter()
        .filter_map(|kind| assoc_string(&key, kind))
        .map(|value| value.to_lowercase())
        .collect();

    // Resolving every shortcut takes a moment; only do it when there are handlers to match.
    let targets: Vec<(String, &AppEntry)> = installed
        .iter()
        .filter(|app| app.kind == AppKind::Shortcut)
        .filter_map(|app| {
            let target = resolve_shortcut(&app.path).ok()?.target;
            (!target.is_empty()).then(|| (target.to_lowercase(), app))
        })
        .collect();
    let entry_for = |handler: &Handler| -> AppEntry {
        let name = handler.name.to_lowercase();
        let shortcut = targets
            .iter()
            .find(|(target, _)| *target == name)
            .map(|(_, app)| (*app).clone());
        let packaged = || {
            installed
                .iter()
                .filter(|app| app.kind == AppKind::Packaged)
                .find(|app| {
                    app.id.as_str().eq_ignore_ascii_case(&handler.name)
                        || (app.path.is_absolute()
                            && Path::new(&handler.name).starts_with(&app.path))
                })
                .cloned()
        };
        shortcut.or_else(packaged).unwrap_or_else(|| AppEntry {
            id: AppId::new(handler.name.clone()),
            name: handler.ui_name.clone(),
            keywords: Vec::new(),
            path: PathBuf::from(&handler.name),
            kind: AppKind::FileHandler,
            description: None,
            icon: if Path::new(&handler.name).is_absolute() {
                IconRef::System(PathBuf::from(&handler.name))
            } else {
                IconRef::None
            },
        })
    };

    let mut result = FileHandlers::default();
    for handler in &handlers {
        let entry = entry_for(handler);
        let is_default = result.default.is_none()
            && defaults.iter().any(|value| {
                *value == handler.name.to_lowercase() || *value == entry.id.as_str().to_lowercase()
            });
        if is_default {
            result.default = Some(entry);
        } else {
            result.suggested.push(entry);
        }
    }
    Ok(result)
}

/// Opens `path` through the registered handler that is `app`, as Explorer's "Open with"
/// does, so that the handler's own command line or DDE conversation is used. Returns
/// `Ok(false)` when no handler for the file's type is `app`.
fn invoke_handler(app: &AppEntry, path: &Path) -> Result<bool> {
    let wanted = match app.kind {
        AppKind::FileHandler => app.path.to_string_lossy().to_lowercase(),
        AppKind::Shortcut => match resolve_shortcut(&app.path) {
            Ok(shortcut) if !shortcut.target.is_empty() => shortcut.target.to_lowercase(),
            _ => return Ok(false),
        },
        _ => return Ok(false),
    };
    let Some(key) = association_key(path) else {
        return Ok(false);
    };
    let Some(handler) = enum_handlers(&key)?
        .into_iter()
        .find(|handler| handler.name.to_lowercase() == wanted)
    else {
        return Ok(false);
    };
    // SAFETY: standard COM calls; the string outlives them.
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None)
            .map_err(|err| Error::os("SHCreateItemFromParsingName", err))?;
        let data: IDataObject = item
            .BindToHandler(None, &BHID_DataObject)
            .map_err(|err| Error::os("IShellItem::BindToHandler", err))?;
        handler
            .object
            .Invoke(&data)
            .map_err(|err| Error::launch(&app.name, err))?;
    }
    Ok(true)
}

/// Opens a file through the file type handler that is the app, when there is one;
/// otherwise starts a shortcut's target with the path or URL as its argument, or activates
/// a packaged app for the file or the URL's protocol, as the shell's "Open with" does.
pub(crate) fn open_with(app: &AppEntry, target: OpenTarget<'_>) -> Result<()> {
    let _com = ComGuard::new();
    if app.kind == AppKind::Packaged {
        return activate_packaged_for(app, target);
    }
    if let OpenTarget::Path(path) = target {
        match invoke_handler(app, path) {
            Ok(true) => return Ok(()),
            Ok(false) if app.kind == AppKind::FileHandler => {
                return Err(Error::launch(
                    &app.name,
                    "it is no longer registered for this type of file",
                ));
            }
            Ok(false) => {}
            Err(err) => log::debug!("no association handler for {}: {err}", app.name),
        }
    } else if app.kind == AppKind::FileHandler {
        return Err(Error::unsupported("opening URLs with a file type handler"));
    }
    let argument = match target {
        OpenTarget::Path(path) => path.to_string_lossy().into_owned(),
        OpenTarget::Url(url) => url.to_owned(),
    };
    launch(
        app,
        &LaunchOptions {
            args: vec![argument],
            ..LaunchOptions::default()
        },
    )
}

fn activate_packaged_for(app: &AppEntry, target: OpenTarget<'_>) -> Result<()> {
    let parsing_name = match target {
        OpenTarget::Path(path) => HSTRING::from(path.as_os_str()),
        OpenTarget::Url(url) => HSTRING::from(url),
    };
    // SAFETY: standard COM calls; the strings outlive them.
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&parsing_name, None)
            .map_err(|err| Error::os("SHCreateItemFromParsingName", err))?;
        let items: IShellItemArray = SHCreateShellItemArrayFromShellItem(&item)
            .map_err(|err| Error::os("SHCreateShellItemArrayFromShellItem", err))?;
        let manager: IApplicationActivationManager =
            CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_LOCAL_SERVER)
                .map_err(|err| Error::os("IApplicationActivationManager", err))?;
        let app_id = HSTRING::from(app.id.as_str());
        let activated = match target {
            OpenTarget::Path(_) => manager.ActivateForFile(&app_id, &items, &HSTRING::from("open")),
            OpenTarget::Url(_) => manager.ActivateForProtocol(&app_id, &items),
        };
        activated.map_err(|err| Error::launch(&app.name, err))?;
    }
    Ok(())
}

pub(crate) fn can_run_elevated(app: &AppEntry) -> bool {
    app.kind == AppKind::Shortcut
}

pub(crate) fn launch(app: &AppEntry, options: &LaunchOptions) -> Result<()> {
    let _com = ComGuard::new();
    if app.kind == AppKind::Packaged {
        return activate_packaged(app, options);
    }
    if app.kind == AppKind::FileHandler {
        return Err(Error::unsupported(
            "starting a file type handler without a file",
        ));
    }
    if !options.env.is_empty() {
        if options.elevated {
            return Err(Error::unsupported(
                "environment variables together with run as administrator",
            ));
        }
        return create_process(app, options);
    }
    let verb = options.elevated.then_some("runas");
    if options.args.is_empty() && options.working_dir.is_none() {
        return shell_execute(&app.name, app.path.as_os_str(), verb, "", None);
    }
    let shortcut = resolve_shortcut(&app.path)?;
    let extra = join_args(&options.args);
    let working_dir = options.working_dir.clone().or_else(|| {
        Some(PathBuf::from(&shortcut.working_dir)).filter(|d| !d.as_os_str().is_empty())
    });
    if shortcut.target.is_empty() {
        // Shortcuts to shell items or advertised installers have no plain target.
        return shell_execute(
            &app.name,
            app.path.as_os_str(),
            verb,
            &extra,
            working_dir.as_deref(),
        );
    }
    let parameters = append(&shortcut.arguments, &extra);
    shell_execute(
        &app.name,
        OsStr::new(&shortcut.target),
        verb,
        &parameters,
        working_dir.as_deref(),
    )
}

pub(crate) fn shell_execute(
    name: &str,
    file: &OsStr,
    verb: Option<&str>,
    parameters: &str,
    working_dir: Option<&Path>,
) -> Result<()> {
    let file = to_wide(file);
    let verb = verb.map(|v| to_wide(OsStr::new(v)));
    let parameters = to_wide(OsStr::new(parameters));
    let directory = working_dir.map(|d| to_wide(d.as_os_str()));
    let pcwstr = |v: &Option<Vec<u16>>| v.as_ref().map_or(PCWSTR::null(), |v| PCWSTR(v.as_ptr()));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: u32::try_from(size_of::<SHELLEXECUTEINFOW>()).unwrap_or(u32::MAX),
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: pcwstr(&verb),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(parameters.as_ptr()),
        lpDirectory: pcwstr(&directory),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: all strings outlive the call; `info` is fully initialized.
    unsafe { ShellExecuteExW(&raw mut info) }.map_err(|err| Error::launch(name, err))
}

fn activate_packaged(app: &AppEntry, options: &LaunchOptions) -> Result<()> {
    if options.elevated || !options.env.is_empty() || options.working_dir.is_some() {
        return Err(Error::unsupported(
            "packaged apps accept only arguments, not elevation, environment or working folder",
        ));
    }
    let arguments = join_args(&options.args);
    // SAFETY: standard COM activation; the strings outlive the call.
    unsafe {
        let manager: IApplicationActivationManager =
            CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_LOCAL_SERVER)
                .map_err(|err| Error::os("IApplicationActivationManager", err))?;
        manager
            .ActivateApplication(
                &HSTRING::from(app.id.as_str()),
                &HSTRING::from(arguments.as_str()),
                AO_NONE,
            )
            .map_err(|err| Error::launch(&app.name, err))?;
    }
    Ok(())
}

/// Starts the shortcut's target with extra environment variables.
fn create_process(app: &AppEntry, options: &LaunchOptions) -> Result<()> {
    let shortcut = resolve_shortcut(&app.path)?;
    let target = PathBuf::from(&shortcut.target);
    if !target
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
    {
        return Err(Error::unsupported(
            "environment variables need a shortcut to an .exe",
        ));
    }
    let command_line = append(
        &append(&join_args(&[target.to_string_lossy()]), &shortcut.arguments),
        &join_args(&options.args),
    );
    let mut command_line = to_wide(OsStr::new(&command_line));
    let environment = environment_block(&options.env);
    let working_dir = options
        .working_dir
        .clone()
        .or_else(|| Some(PathBuf::from(&shortcut.working_dir)).filter(|d| d.is_dir()))
        .or_else(|| target.parent().map(Path::to_path_buf));
    let working_dir = working_dir.map(|d| HSTRING::from(d.as_os_str()));
    let startup = STARTUPINFOW {
        cb: u32::try_from(size_of::<STARTUPINFOW>()).unwrap_or(u32::MAX),
        ..Default::default()
    };
    let mut process = PROCESS_INFORMATION::default();
    // SAFETY: all buffers outlive the call; the command line buffer is mutable as required.
    unsafe {
        CreateProcessW(
            &HSTRING::from(target.as_os_str()),
            Some(PWSTR(command_line.as_mut_ptr())),
            None,
            None,
            false,
            CREATE_UNICODE_ENVIRONMENT
                | CREATE_NEW_CONSOLE
                | CREATE_NEW_PROCESS_GROUP
                | CREATE_DEFAULT_ERROR_MODE,
            Some(environment.as_ptr().cast()),
            working_dir
                .as_ref()
                .map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
            &raw const startup,
            &raw mut process,
        )
        .map_err(|err| Error::launch(&app.name, err))?;
        let _ = CloseHandle(process.hThread);
        let _ = CloseHandle(process.hProcess);
    }
    Ok(())
}

/// Builds a Unicode environment block: the current environment with `extra` applied, sorted
/// case-insensitively as Windows expects.
fn environment_block(extra: &[(String, String)]) -> Vec<u16> {
    let mut vars: Vec<(OsString, OsString)> = std::env::vars_os()
        .filter(|(key, _)| {
            !extra
                .iter()
                .any(|(k, _)| OsStr::new(k).eq_ignore_ascii_case(key))
        })
        .collect();
    vars.extend(
        extra
            .iter()
            .map(|(k, v)| (OsString::from(k), OsString::from(v))),
    );
    vars.sort_by_key(|(key, _)| key.to_ascii_uppercase());
    let mut block = Vec::new();
    for (key, value) in vars {
        block.extend(key.encode_wide());
        block.push(u16::from(b'='));
        block.extend(value.encode_wide());
        block.push(0);
    }
    block.push(0);
    block
}

pub(crate) fn load_icon(icon: &IconRef, size: u32) -> Result<Option<Vec<u8>>> {
    let IconRef::System(path) = icon else {
        return Ok(None);
    };
    let _com = ComGuard::new();
    let Some(item) = shell_item(path.as_os_str()) else {
        return Ok(None);
    };
    let factory: IShellItemImageFactory = item
        .cast()
        .map_err(|err| Error::os("IShellItemImageFactory", err))?;
    let pixels_wide = i32::try_from(size).map_err(|_| Error::Icon("icon size too large".into()))?;
    // SAFETY: the factory returns an HBITMAP that we own and delete below.
    let bitmap = match unsafe {
        factory.GetImage(
            SIZE {
                cx: pixels_wide,
                cy: pixels_wide,
            },
            SIIGBF_ICONONLY,
        )
    } {
        Ok(bitmap) => bitmap,
        Err(err) => {
            log::debug!("no icon for {}: {err}", path.display());
            return Ok(None);
        }
    };
    let pixels = bitmap_pixels(bitmap);
    // SAFETY: the bitmap is ours and no longer used.
    unsafe {
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
    }
    let (width, height, rgba) = pixels?;
    icon::rgba_to_png(width, height, rgba, size).map(Some)
}

/// Reads a 32-bit top-down copy of a bitmap and converts it to straight-alpha RGBA.
fn bitmap_pixels(bitmap: HBITMAP) -> Result<(u32, u32, Vec<u8>)> {
    let mut header = BITMAP::default();
    let header_size = i32::try_from(size_of::<BITMAP>()).unwrap_or(i32::MAX);
    // SAFETY: `header` is a valid out buffer of the given size.
    let written = unsafe {
        GetObjectW(
            HGDIOBJ(bitmap.0),
            header_size,
            Some((&raw mut header).cast::<c_void>()),
        )
    };
    if written == 0 {
        return Err(Error::os("GetObjectW", "cannot read bitmap header"));
    }
    let width =
        u32::try_from(header.bmWidth).map_err(|_| Error::Icon("bad bitmap width".into()))?;
    let height = header.bmHeight.unsigned_abs();
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: u32::try_from(size_of::<BITMAPINFOHEADER>()).unwrap_or(u32::MAX),
            biWidth: header.bmWidth,
            biHeight: -header.bmHeight.abs(), // negative: top-down rows
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let len = usize::try_from(u64::from(width) * u64::from(height) * 4)
        .map_err(|_| Error::Icon("bitmap too large".into()))?;
    let mut pixels = vec![0u8; len];
    // SAFETY: the DC is created and deleted here; `pixels` holds width × height × 4 bytes.
    let lines = unsafe {
        let dc = CreateCompatibleDC(None);
        let lines = GetDIBits(
            dc,
            bitmap,
            0,
            height,
            Some(pixels.as_mut_ptr().cast::<c_void>()),
            &raw mut info,
            DIB_RGB_COLORS,
        );
        let _ = DeleteDC(dc);
        lines
    };
    if lines == 0 {
        return Err(Error::os("GetDIBits", "cannot read bitmap pixels"));
    }
    bgra_premultiplied_to_rgba(&mut pixels);
    Ok((width, height, pixels))
}

/// Converts premultiplied BGRA (as the shell returns) to straight RGBA in place. Bitmaps
/// without any alpha are treated as opaque.
fn bgra_premultiplied_to_rgba(pixels: &mut [u8]) {
    let has_alpha = pixels.chunks_exact(4).any(|p| p[3] != 0);
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
        if !has_alpha {
            pixel[3] = 255;
        } else if pixel[3] != 0 && pixel[3] != 255 {
            let alpha = u16::from(pixel[3]);
            for channel in &mut pixel[..3] {
                *channel =
                    u8::try_from((u16::from(*channel) * 255 + alpha / 2) / alpha).unwrap_or(255);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_premultiplied_bgra() {
        let mut pixels = vec![10, 20, 30, 255, 0, 64, 128, 128, 0, 0, 0, 0];
        bgra_premultiplied_to_rgba(&mut pixels);
        assert_eq!(pixels, [30, 20, 10, 255, 255, 128, 0, 128, 0, 0, 0, 0]);
        let mut opaque = vec![1, 2, 3, 0];
        bgra_premultiplied_to_rgba(&mut opaque);
        assert_eq!(opaque, [3, 2, 1, 255]);
    }

    #[test]
    fn environment_block_overrides_and_terminates() {
        let block = environment_block(&[("SPELLBAR_TEST_VAR".into(), "1".into())]);
        assert_eq!(&block[block.len() - 2..], &[0, 0]);
        let text = String::from_utf16_lossy(&block);
        assert_eq!(text.matches("SPELLBAR_TEST_VAR=1\0").count(), 1);
    }
}
