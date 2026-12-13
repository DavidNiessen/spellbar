//! macOS: application bundles in the standard folders, launched through `NSWorkspace`.
//!
//! Discovery scans the application folders two levels deep (vendor folders such as
//! `/Applications/Utilities` are common) without descending into bundles, and reads each
//! bundle's `Info.plist` with the `plist` crate rather than Launch Services, which keeps it fast
//! and free of main-thread requirements. Background-only bundles are skipped.
//!
//! Launching uses `NSWorkspace openApplicationAtURL:configuration:completionHandler:`, which
//! supports arguments and environment variables and reports failures (such as a damaged or
//! quarantined app) through the completion handler. If the app is already running, macOS
//! activates it and ignores the arguments, as Finder and the Dock do.
//!
//! The applications for a file come from Launch Services: `NSWorkspace
//! URLsForApplicationsToOpenURL:` on macOS 12 and later, `LSCopyApplicationURLsForURL`
//! before, and `URLForApplicationToOpenURL:` for the default.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use block2::RcBlock;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::NSObjectProtocol as _;
use objc2::{AllocAnyThread, sel};
use objc2_app_kit::{
    NSBitmapImageFileType, NSBitmapImageRep, NSRunningApplication, NSWorkspace,
    NSWorkspaceOpenConfiguration,
};
use objc2_foundation::{
    NSArray, NSDictionary, NSError, NSLocale, NSPoint, NSRect, NSSize, NSString, NSURL,
};

use super::bundle::{self, BundleInfo, Strings};
use super::{
    AppEntry, AppId, AppKind, Candidate, FileHandlers, IconRef, LaunchOptions, OpenTarget, icon,
};
use crate::{Error, Result};

/// Folders scanned for bundles, in priority order.
const APP_DIRS: &[&str] = &[
    "/Applications",
    "/Applications/Utilities",
    "/System/Applications",
    "/System/Applications/Utilities",
    "/System/Library/CoreServices/Applications",
];

/// Bundles outside the application folders that users expect to find.
const EXTRA_BUNDLES: &[&str] = &["/System/Library/CoreServices/Finder.app"];

/// Folder levels below an application folder that may contain bundles.
const MAX_DEPTH: usize = 2;

/// How long to wait for Launch Services to confirm a launch before assuming it is under way.
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(10);

pub(crate) fn app_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = APP_DIRS.iter().map(PathBuf::from).collect();
    if let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) {
        dirs.insert(1, PathBuf::from(home).join("Applications"));
    }
    dirs
}

#[expect(clippy::unnecessary_wraps, reason = "same signature on every platform")]
pub(crate) fn discover() -> Result<Vec<Candidate>> {
    let languages = preferred_languages();
    let mut bundles = Vec::new();
    for dir in app_dirs() {
        collect_bundles(&dir, 0, &mut bundles);
    }
    bundles.extend(
        EXTRA_BUNDLES
            .iter()
            .map(PathBuf::from)
            .filter(|p| p.is_dir()),
    );

    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(bundles.len());
    for path in bundles {
        // /Applications/Utilities is reached both directly and from /Applications; symlinks
        // may point at the same bundle.
        let canonical = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if !seen.insert(canonical.clone()) {
            continue;
        }
        if let Some(candidate) = read_bundle(&path, &canonical, &languages) {
            out.push(candidate);
        }
    }
    Ok(out)
}

fn collect_bundles(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut found: Vec<PathBuf> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') {
            continue;
        }
        if !std::fs::metadata(&path).is_ok_and(|m| m.is_dir()) {
            continue;
        }
        if name.ends_with(".app") {
            found.push(path);
        } else if depth + 1 < MAX_DEPTH && !name.contains('.') {
            // Plain folders only: skip other bundle types (.framework, .bundle, ...).
            collect_bundles(&path, depth + 1, &mut found);
        }
    }
    found.sort();
    out.extend(found);
}

fn read_bundle(path: &Path, canonical: &Path, languages: &[String]) -> Option<Candidate> {
    let plist_path = path.join("Contents/Info.plist");
    let info = match std::fs::read(&plist_path)
        .map_err(|e| e.to_string())
        .and_then(|b| BundleInfo::parse(&b))
    {
        Ok(info) => info,
        Err(err) => {
            log::debug!("skipping {}: {err}", path.display());
            return None;
        }
    };
    if !info.is_launchable() {
        return None;
    }
    let localized = if info.has_localized_name {
        localized_strings(path, languages)
    } else {
        None
    };
    let (name, keywords) = bundle::names(path, &info, localized.as_ref());
    if name.trim().is_empty() {
        return None;
    }
    let id = info
        .identifier
        .clone()
        .unwrap_or_else(|| path.to_string_lossy().into_owned());
    let mut entry = AppEntry {
        id: AppId::new(id),
        name,
        keywords,
        path: path.to_path_buf(),
        kind: AppKind::Bundle,
        description: None,
        icon: IconRef::System(path.to_path_buf()),
    };
    super::normalize_keywords(&mut entry);
    Some(Candidate::new(
        entry,
        Some(canonical.to_string_lossy().to_lowercase()),
    ))
}

/// Localized `Info.plist` strings in the user's preferred language.
fn localized_strings(bundle_path: &Path, languages: &[String]) -> Option<Strings> {
    let resources = bundle::resources_dir(bundle_path);
    for language in bundle::language_candidates(languages) {
        let file = resources.join(format!("{language}.lproj/InfoPlist.strings"));
        if let Ok(bytes) = std::fs::read(&file)
            && let Some(strings) = bundle::parse_strings(&bytes)
        {
            return Some(strings);
        }
    }
    let table = std::fs::read(resources.join("InfoPlist.loctable")).ok()?;
    bundle::parse_loctable(&table, languages)
}

fn preferred_languages() -> Vec<String> {
    autoreleasepool(|_| {
        NSLocale::preferredLanguages()
            .to_vec()
            .iter()
            .map(ToString::to_string)
            .collect()
    })
}

/// The applications Launch Services offers for a file or folder. Bundles are matched to
/// `installed` by their resolved path; others are read like discovered bundles.
pub(crate) fn handlers_for(path: &Path, installed: &[AppEntry]) -> Result<FileHandlers> {
    let (default, all) = autoreleasepool(|_| -> Result<_> {
        let url = NSURL::from_file_path(path)
            .ok_or_else(|| Error::os("NSURL", "the path is not a valid file URL"))?;
        let workspace = NSWorkspace::sharedWorkspace();
        let default = workspace
            .URLForApplicationToOpenURL(&url)
            .and_then(|app| app.to_file_path());
        let all: Vec<PathBuf> = if workspace.respondsToSelector(sel!(URLsForApplicationsToOpenURL:))
        {
            workspace
                .URLsForApplicationsToOpenURL(&url)
                .iter()
                .filter_map(|app| app.to_file_path())
                .collect()
        } else {
            application_urls_before_monterey(&url)
        };
        Ok((default, all))
    })?;

    let languages = preferred_languages();
    let installed: Vec<(PathBuf, &AppEntry)> = installed
        .iter()
        .filter(|app| app.kind == AppKind::Bundle)
        .map(|app| (canonical(&app.path), app))
        .collect();
    let entry = |bundle: &Path| -> Option<AppEntry> {
        let resolved = canonical(bundle);
        installed
            .iter()
            .find(|(path, _)| *path == resolved)
            .map(|(_, app)| (*app).clone())
            .or_else(|| read_bundle(bundle, &resolved, &languages).map(|c| c.entry))
    };
    let default_path = default.as_deref().map(canonical);
    Ok(FileHandlers {
        default: default.as_deref().and_then(entry),
        suggested: all
            .iter()
            .filter(|bundle| Some(canonical(bundle)) != default_path)
            .filter_map(|bundle| entry(bundle))
            .collect(),
    })
}

fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// `LSCopyApplicationURLsForURL`, for macOS releases without `URLsForApplicationsToOpenURL:`.
#[expect(deprecated, reason = "the replacement needs macOS 12")]
fn application_urls_before_monterey(url: &NSURL) -> Vec<PathBuf> {
    use objc2_core_foundation::CFURL;
    use objc2_core_services::{LSCopyApplicationURLsForURL, LSRolesMask};

    let cf_url: *const NSURL = url;
    // SAFETY: NSURL is toll-free bridged with CFURL; the reference lives as long as `url`.
    let cf_url = unsafe { &*cf_url.cast::<CFURL>() };
    // SAFETY: a valid URL and role mask; the returned array is owned by the CFRetained.
    let Some(retained) = (unsafe { LSCopyApplicationURLsForURL(cf_url, LSRolesMask::All) }) else {
        return Vec::new();
    };
    let array: *const NSArray<NSURL> = objc2_core_foundation::CFRetained::as_ptr(&retained)
        .as_ptr()
        .cast();
    // SAFETY: CFArray is toll-free bridged with NSArray, and Launch Services fills it with
    // CFURLs; `retained` keeps it alive while it is read.
    let urls = unsafe { &*array };
    urls.iter().filter_map(|app| app.to_file_path()).collect()
}

/// Hands a file or URL to the app through Launch Services, which starts the app or passes it
/// to the running instance.
pub(crate) fn open_with(app: &AppEntry, target: OpenTarget<'_>) -> Result<()> {
    let receiver = autoreleasepool(|_| -> Result<_> {
        let app_url = NSURL::from_file_path(&app.path)
            .ok_or_else(|| Error::launch(&app.name, "invalid bundle path"))?;
        let url = match target {
            OpenTarget::Path(path) => NSURL::from_file_path(path)
                .ok_or_else(|| Error::launch(&app.name, "invalid file path"))?,
            OpenTarget::Url(url) => NSURL::URLWithString(&NSString::from_str(url))
                .ok_or_else(|| Error::InvalidUrl(url.to_owned()))?,
        };
        let configuration = NSWorkspaceOpenConfiguration::configuration();
        configuration.setActivates(true);
        let (sender, receiver) = mpsc::channel::<Option<String>>();
        let handler = RcBlock::new(
            move |_app: *mut NSRunningApplication, error: *mut NSError| {
                // SAFETY: Launch Services passes either null or a valid NSError.
                let message =
                    unsafe { error.as_ref() }.map(|e| e.localizedDescription().to_string());
                let _ = sender.send(message);
            },
        );
        NSWorkspace::sharedWorkspace()
            .openURLs_withApplicationAtURL_configuration_completionHandler(
                &NSArray::from_retained_slice(&[url]),
                &app_url,
                &configuration,
                Some(&handler),
            );
        Ok(receiver)
    })?;
    wait_for_launch(&app.name, &receiver)
}

/// Waits for Launch Services to report on a launch. A slow launch is not an error: the app
/// may still be starting.
fn wait_for_launch(name: &str, receiver: &mpsc::Receiver<Option<String>>) -> Result<()> {
    match receiver.recv_timeout(LAUNCH_TIMEOUT) {
        Ok(None) | Err(mpsc::RecvTimeoutError::Timeout) => Ok(()),
        Ok(Some(message)) => Err(Error::launch(name, message)),
        Err(mpsc::RecvTimeoutError::Disconnected) => Err(Error::launch(
            name,
            "Launch Services did not report a result",
        )),
    }
}

pub(crate) fn can_run_elevated(_app: &AppEntry) -> bool {
    false
}

pub(crate) fn launch(app: &AppEntry, options: &LaunchOptions) -> Result<()> {
    if options.elevated {
        return Err(Error::unsupported("running apps as administrator on macOS"));
    }
    if options.working_dir.is_some() {
        return Err(Error::unsupported(
            "setting the working directory of macOS apps",
        ));
    }
    let receiver = autoreleasepool(|_| -> Result<_> {
        let url = NSURL::from_file_path(&app.path)
            .ok_or_else(|| Error::launch(&app.name, "invalid bundle path"))?;
        let configuration = NSWorkspaceOpenConfiguration::configuration();
        configuration.setActivates(true);
        if !options.args.is_empty() {
            let args: Vec<Retained<NSString>> =
                options.args.iter().map(|a| NSString::from_str(a)).collect();
            configuration.setArguments(&NSArray::from_retained_slice(&args));
        }
        if !options.env.is_empty() {
            let keys: Vec<Retained<NSString>> = options
                .env
                .iter()
                .map(|(k, _)| NSString::from_str(k))
                .collect();
            let values: Vec<Retained<NSString>> = options
                .env
                .iter()
                .map(|(_, v)| NSString::from_str(v))
                .collect();
            let keys: Vec<&NSString> = keys.iter().map(|k| &**k).collect();
            let values: Vec<&NSString> = values.iter().map(|v| &**v).collect();
            configuration.setEnvironment(&NSDictionary::from_slices(&keys, &values));
        }

        let (sender, receiver) = mpsc::channel::<Option<String>>();
        let handler = RcBlock::new(
            move |_app: *mut NSRunningApplication, error: *mut NSError| {
                // SAFETY: Launch Services passes either null or a valid NSError.
                let message =
                    unsafe { error.as_ref() }.map(|e| e.localizedDescription().to_string());
                let _ = sender.send(message);
            },
        );
        NSWorkspace::sharedWorkspace().openApplicationAtURL_configuration_completionHandler(
            &url,
            &configuration,
            Some(&handler),
        );
        Ok(receiver)
    })?;
    wait_for_launch(&app.name, &receiver)
}

pub(crate) fn load_icon(icon: &IconRef, size: u32) -> Result<Option<Vec<u8>>> {
    let IconRef::System(path) = icon else {
        return Ok(None);
    };
    if !path.exists() {
        return Ok(None);
    }
    let png = autoreleasepool(|_| -> Option<Vec<u8>> {
        let workspace = NSWorkspace::sharedWorkspace();
        let image = workspace.iconForFile(&NSString::from_str(&path.to_string_lossy()));
        let points = f64::from(size);
        let mut rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(points, points));
        // SAFETY: `rect` is a valid pointer for the duration of the call; no hints are passed.
        let cg_image =
            unsafe { image.CGImageForProposedRect_context_hints(&raw mut rect, None, None) }?;
        let bitmap = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &cg_image);
        // SAFETY: an empty properties dictionary is valid for PNG encoding.
        let data = unsafe {
            bitmap.representationUsingType_properties(
                NSBitmapImageFileType::PNG,
                &NSDictionary::new(),
            )
        }?;
        Some(data.to_vec())
    });
    match png {
        Some(png) => icon::png_to_size(&png, size).map(Some),
        None => Ok(None),
    }
}
