//! The store's flows against fixtures on disk: a git marketplace in a bare repository
//! (`file://`), direct installs from a folder, a package and a repository, and a signed
//! official catalogue.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::json;
use spellbar_broker::{Broker, LockedSource};
use spellbar_plugin::{Capabilities, Package, PluginId};

use super::*;
use crate::git::tests::{bare_repo, commit_files, tag};
use crate::package::tests::zip_of;
use crate::signature::tests::TestKey;

fn id(text: &str) -> PluginId {
    PluginId::parse(text).expect("id")
}

fn manifest(id: &str, version: &str, capabilities: &serde_json::Value) -> String {
    serde_json::to_string_pretty(&json!({
        "id": id,
        "name": "Hello",
        "version": version,
        "description": "Says hello.",
        "author": "Acme",
        "license": "MIT",
        "icon": "assets/icon.png",
        "categories": ["productivity"],
        "engine": "^1.0.0",
        "capabilities": capabilities,
        "commands": [{ "name": "say-hello", "title": "Say Hello", "mode": "no-view" }]
    }))
    .expect("json")
}

/// The files of a built plugin, at `prefix` in a repository.
fn plugin_files(
    prefix: &str,
    id: &str,
    version: &str,
    capabilities: &serde_json::Value,
) -> Vec<(String, String)> {
    let at = |path: &str| {
        if prefix.is_empty() {
            path.to_owned()
        } else {
            format!("{prefix}/{path}")
        }
    };
    vec![
        (at("spellbar.json"), manifest(id, version, capabilities)),
        (at("dist/say-hello.js"), "export default () => {}".into()),
        (at("assets/icon.png"), "png".into()),
        (at("README.md"), format!("# Hello\n\nVersion {version}.")),
        (at("metadata/1.png"), "screenshot".into()),
        (at("src/say-hello.ts"), "source".into()),
    ]
}

fn marketplace_file(plugins: &serde_json::Value) -> String {
    json!({
        "name": "acme-tools",
        "title": "Acme Tools",
        "description": "Acme's plugins.",
        "owner": { "name": "Acme" },
        "plugins": plugins
    })
    .to_string()
}

struct Fixture {
    dir: tempfile::TempDir,
    broker: Arc<Broker>,
    market: Market,
}

impl Fixture {
    fn new() -> Self {
        Self::with_official(OfficialSource {
            index_url: "/nowhere/index.json".into(),
            keys: TrustedKeys::parse([]).expect("keys"),
        })
    }

    fn with_official(official: OfficialSource) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let broker = Arc::new(
            Broker::open_in(
                &dir.path().join("config"),
                &dir.path().join("data"),
                "/home/ada".into(),
            )
            .expect("broker"),
        );
        let market = Market::new(
            Self::paths(dir.path()),
            official,
            Arc::clone(&broker),
            Arc::new(LocalFetcher),
        );
        Self {
            dir,
            broker,
            market,
        }
    }

    fn paths(root: &Path) -> MarketPaths {
        MarketPaths {
            plugins: root.join("data/plugins"),
            themes: root.join("data/themes"),
            cache: root.join("cache"),
        }
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.dir.path().join(relative)
    }

    /// The same store opened again, as after a restart.
    fn reopen(&self, official: OfficialSource) -> Market {
        Market::new(
            Self::paths(self.dir.path()),
            official,
            Arc::clone(&self.broker),
            Arc::new(LocalFetcher),
        )
    }
}

fn commit(repo: &gix::Repository, files: &[(String, String)], message: &str) -> gix::ObjectId {
    let borrowed: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, content)| (path.as_str(), content.as_str()))
        .collect();
    commit_files(repo, &borrowed, message)
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one flow from adding to uninstalling"
)]
fn a_git_marketplace_from_add_to_uninstall() {
    let fixture = Fixture::new();
    let repo_path = fixture.path("acme.git");
    let repo = bare_repo(&repo_path);
    let clipboard = json!({ "clipboard": ["write"] });
    let mut files = plugin_files("plugins/hello", "acme.hello", "1.0.0", &clipboard);
    files.push((
        "spellbar-marketplace.json".into(),
        marketplace_file(&json!([
            { "id": "acme.hello", "source": "./plugins/hello", "featured": true },
            { "id": "acme.broken", "source": "./plugins/missing" }
        ])),
    ));
    let first = commit(&repo, &files, "first");

    // Add by file:// URL.
    let url = format!("file://{}", repo_path.display());
    let info = fixture
        .market
        .add_marketplace(&url, Path::new("/"))
        .expect("add");
    assert_eq!(info.name, "acme-tools");
    assert_eq!(info.title, "Acme Tools");
    assert_eq!(info.plugins, 1);
    assert_eq!(
        info.commit.as_deref(),
        Some(first.to_hex().to_string().as_str())
    );
    assert_eq!(info.problems.len(), 1, "{:?}", info.problems);
    assert!(
        info.problems[0].contains("acme.broken"),
        "{:?}",
        info.problems
    );
    let again = fixture
        .market
        .add_marketplace(&url, Path::new("/"))
        .expect_err("twice");
    assert!(again.0.contains("added already"), "{again}");

    // Browse.
    let listings = fixture.market.listings();
    let listing = listings
        .iter()
        .find(|listing| listing.entry.id == id("acme.hello"))
        .expect("listed");
    assert!(listing.entry.featured);
    assert!(listing.icon.as_ref().is_some_and(|icon| icon.is_file()));
    assert!(listing.installed.is_none());
    let detail = fixture
        .market
        .detail("acme-tools", &id("acme.hello"))
        .expect("detail");
    assert_eq!(detail.readme.as_deref(), Some("# Hello\n\nVersion 1.0.0."));
    assert_eq!(detail.screenshots.len(), 1);
    assert_eq!(
        detail.trust,
        Trust::Marketplace {
            name: "acme-tools".into(),
            title: "Acme Tools".into()
        }
    );
    assert_eq!(detail.capabilities[0].key, "clipboard");

    // Install with disclosure.
    let plan = fixture
        .market
        .prepare("acme-tools", &id("acme.hello"))
        .expect("prepare");
    assert_eq!(plan.version, "1.0.0");
    assert_eq!(
        plan.commit.as_deref(),
        Some(first.to_hex().to_string().as_str())
    );
    assert_eq!(plan.added.len(), 1);
    assert!(plan.installed_version.is_none());
    fixture.market.commit(plan.token).expect("commit");
    let folder = fixture.path("data/plugins/acme.hello");
    let package = Package::load(&folder).expect("installed package loads");
    assert_eq!(package.manifest.version.to_string(), "1.0.0");
    assert!(!folder.join("src").exists(), "sources stay out");
    let lock_file = fixture.broker.plugins_lock();
    let entry = &lock_file.plugins[&id("acme.hello")];
    let install = entry.install.as_ref().expect("install");
    assert_eq!(install.marketplace.as_deref(), Some("acme-tools"));
    assert_eq!(
        install.source,
        LockedSource::Git {
            url: repo_path.to_string_lossy().into_owned(),
            reference: None,
            path: Some("plugins/hello".into()),
        }
    );
    assert!(install.resolved.tree_sha256.is_some());
    assert_eq!(
        entry
            .grant
            .as_ref()
            .expect("grant")
            .capabilities
            .clipboard
            .len(),
        1
    );
    let text = fs::read_to_string(fixture.path("config/plugins.lock")).expect("lock");
    assert!(text.contains("[marketplaces.acme-tools]"), "{text}");

    // The user turns the clipboard off; then version 1.1.0 asks for the network too.
    fixture
        .broker
        .revoke(&id("acme.hello"), "clipboard")
        .expect("revoke");
    let wider = json!({ "clipboard": ["write"], "network": ["api.example.com"] });
    let mut files = plugin_files("plugins/hello", "acme.hello", "1.1.0", &wider);
    files.push((
        "spellbar-marketplace.json".into(),
        marketplace_file(&json!([{ "id": "acme.hello", "source": "./plugins/hello" }])),
    ));
    let second = commit(&repo, &files, "second");
    let info = fixture.market.refresh("acme-tools").expect("refresh");
    assert_eq!(
        info.commit.as_deref(),
        Some(second.to_hex().to_string().as_str())
    );
    assert!(info.problems.is_empty());
    let installed = fixture.market.installed();
    assert_eq!(installed[0].update.as_deref(), Some("1.1.0"));
    assert!(
        fixture
            .market
            .listings()
            .iter()
            .any(|listing| listing.update && listing.installed.as_deref() == Some("1.0.0"))
    );

    let plan = fixture
        .market
        .prepare_update(&id("acme.hello"))
        .expect("update");
    assert_eq!(plan.installed_version.as_deref(), Some("1.0.0"));
    let added: Vec<&str> = plan.added.iter().map(|info| info.key).collect();
    assert_eq!(added, ["network"], "only the new capability needs approval");
    assert!(plan.replaces.is_none());
    fixture.market.commit(plan.token).expect("commit update");
    let grant = fixture.broker.grant(&id("acme.hello")).expect("grant");
    assert_eq!(grant.capabilities.network, ["api.example.com"]);
    assert_eq!(
        grant.revoked,
        ["clipboard"],
        "a revocation survives the update"
    );
    assert!(fixture.market.installed()[0].update.is_none());
    let again = fixture
        .market
        .prepare_update(&id("acme.hello"))
        .expect_err("current");
    assert!(again.0.contains("installed already"), "{again}");

    // After a restart the store has the catalogue without fetching.
    let reopened = fixture.reopen(OfficialSource {
        index_url: "/nowhere/index.json".into(),
        keys: TrustedKeys::parse([]).expect("keys"),
    });
    assert_eq!(reopened.listings().len(), 1);

    // Uninstall.
    fixture
        .market
        .uninstall(&id("acme.hello"))
        .expect("uninstall");
    assert!(!folder.exists());
    assert!(fixture.broker.grant(&id("acme.hello")).is_none());
    assert!(fixture.market.installed().is_empty());
    assert!(fixture.market.uninstall(&id("acme.hello")).is_err());
}

#[test]
fn removing_a_marketplace_keeps_or_uninstalls_its_plugins() {
    let fixture = Fixture::new();
    // A plain folder marketplace (not a repository).
    let market_folder = fixture.path("acme-folder");
    for (path, content) in plugin_files("plugins/hello", "acme.hello", "1.0.0", &json!({})) {
        let file = market_folder.join(path);
        fs::create_dir_all(file.parent().expect("parent")).expect("mkdir");
        fs::write(file, content).expect("write");
    }
    fs::write(
        market_folder.join("spellbar-marketplace.json"),
        marketplace_file(&json!([{ "id": "acme.hello", "source": "./plugins/hello" }])),
    )
    .expect("write");
    let info = fixture
        .market
        .add_marketplace("./acme-folder", fixture.dir.path())
        .expect("add");
    assert!(info.commit.is_none());
    let plan = fixture
        .market
        .prepare("acme-tools", &id("acme.hello"))
        .expect("prepare");
    assert!(plan.added.is_empty(), "no capabilities, nothing to approve");
    fixture.market.commit(plan.token).expect("commit");

    fixture
        .market
        .remove_marketplace("acme-tools", false)
        .expect("remove");
    let installed = fixture.market.installed();
    assert_eq!(installed.len(), 1);
    assert!(
        installed[0].marketplace.is_none(),
        "kept as a direct install"
    );
    assert!(fixture.market.listings().is_empty());
    assert!(fixture.market.remove_marketplace(OFFICIAL, false).is_err());

    fixture
        .market
        .add_marketplace("./acme-folder", fixture.dir.path())
        .expect("add again");
    let plan = fixture
        .market
        .prepare("acme-tools", &id("acme.hello"))
        .expect("prepare");
    assert!(
        plan.replaces.is_some(),
        "installed directly before: {plan:?}"
    );
    fixture.market.commit(plan.token).expect("commit");
    let gone = fixture
        .market
        .remove_marketplace("acme-tools", true)
        .expect("remove");
    assert_eq!(gone, [id("acme.hello")]);
    assert!(fixture.market.installed().is_empty());
}

#[test]
fn a_copy_of_the_official_marketplace_is_added_under_its_own_name() {
    let fixture = Fixture::new();
    let repo_path = fixture.path("spellbar.git");
    let repo = bare_repo(&repo_path);
    let mut files = plugin_files(
        "extensions/spellbar.hello",
        "spellbar.hello",
        "1.0.0",
        &json!({}),
    );
    let official = |name: &str| {
        json!({
            "name": name,
            "title": "Spellbar",
            "owner": { "name": "Spellbar" },
            "plugins": [{
                "id": "spellbar.hello",
                "source": "extensions/spellbar.hello",
                "maintainers": ["octo"]
            }]
        })
        .to_string()
    };
    files.push(("spellbar-marketplace.json".into(), official(OFFICIAL)));
    commit(&repo, &files, "first");

    let url = format!("file://{}", repo_path.display());
    let info = fixture
        .market
        .add_marketplace(&url, Path::new("/"))
        .expect("add");
    assert_eq!(info.name, OFFICIAL_COPY);
    assert_eq!(info.title, "Spellbar (copy)");
    assert!(!info.official);
    assert_eq!(info.plugins, 1, "{:?}", info.problems);
    let refreshed = fixture.market.refresh(OFFICIAL_COPY).expect("refresh");
    assert_eq!(refreshed.plugins, 1);
    let plan = fixture
        .market
        .prepare(OFFICIAL_COPY, &id("spellbar.hello"))
        .expect("prepare");
    fixture.market.commit(plan.token).expect("install");
    assert_eq!(
        fixture.market.installed()[0].marketplace.as_deref(),
        Some(OFFICIAL_COPY)
    );

    // The other reserved names stay refused.
    let other_path = fixture.path("official.git");
    let other = bare_repo(&other_path);
    commit(
        &other,
        &[("spellbar-marketplace.json".into(), official("official"))],
        "first",
    );
    let refused = fixture
        .market
        .add_marketplace(&format!("file://{}", other_path.display()), Path::new("/"))
        .expect_err("reserved");
    assert!(refused.0.contains("reserved"), "{refused}");
}

#[test]
#[expect(clippy::too_many_lines, reason = "one install per kind of source")]
fn direct_installs() {
    let fixture = Fixture::new();
    let caps = json!({ "notifications": true });

    // A folder.
    let folder = fixture.path("hello");
    for (path, content) in plugin_files("", "acme.hello", "1.0.0", &caps) {
        let file = folder.join(path);
        fs::create_dir_all(file.parent().expect("parent")).expect("mkdir");
        fs::write(file, content).expect("write");
    }
    let plan = fixture
        .market
        .prepare_direct("./hello", fixture.dir.path())
        .expect("folder");
    assert_eq!(plan.trust, Trust::Direct);
    assert!(plan.marketplace.is_none());
    fixture.market.commit(plan.token).expect("commit");
    assert!(
        fixture
            .path("data/plugins/acme.hello/dist/say-hello.js")
            .is_file()
    );

    // The folder changed: an update from the same source.
    fs::write(
        folder.join("spellbar.json"),
        manifest("acme.hello", "1.0.1", &caps),
    )
    .expect("write");
    let plan = fixture
        .market
        .prepare_update(&id("acme.hello"))
        .expect("update");
    assert_eq!(plan.version, "1.0.1");
    assert!(plan.added.is_empty());
    fixture.market.cancel(plan.token);
    assert!(
        fixture.market.commit(plan.token).is_err(),
        "a cancelled plan is gone"
    );

    // A package file, with its checksum recorded.
    let entries: Vec<(String, String)> = plugin_files("", "acme.packed", "2.0.0", &caps)
        .into_iter()
        .filter(|(path, _)| !path.starts_with("src/"))
        .collect();
    let borrowed: Vec<(&str, &[u8])> = entries
        .iter()
        .map(|(path, content)| (path.as_str(), content.as_bytes()))
        .collect();
    let bytes = zip_of(&borrowed, true);
    fs::write(fixture.path("acme.packed-2.0.0.spellbar"), &bytes).expect("write");
    let plan = fixture
        .market
        .prepare_direct("acme.packed-2.0.0.spellbar", fixture.dir.path())
        .expect("bundle");
    assert_eq!(plan.sha256.as_deref(), Some(sha256_hex(&bytes).as_str()));
    fixture.market.commit(plan.token).expect("commit");

    // A local repository at a tag.
    let repo_path = fixture.path("timer.git");
    let repo = bare_repo(&repo_path);
    let first = commit(
        &repo,
        &plugin_files("", "acme.timer", "1.0.0", &caps),
        "first",
    );
    tag(&repo, "v1.0.0", first);
    commit(
        &repo,
        &plugin_files("", "acme.timer", "1.1.0", &caps),
        "second",
    );
    let plan = fixture
        .market
        .prepare_direct(&format!("{}#v1.0.0", repo_path.display()), Path::new("/"))
        .expect("repo");
    assert_eq!(plan.version, "1.0.0");
    assert_eq!(
        plan.commit.as_deref(),
        Some(first.to_hex().to_string().as_str())
    );
    fixture.market.commit(plan.token).expect("commit");

    let ids: Vec<String> = fixture
        .market
        .installed()
        .into_iter()
        .map(|info| format!("{} {}", info.id, info.version))
        .collect();
    assert_eq!(
        ids,
        ["acme.hello 1.0.0", "acme.packed 2.0.0", "acme.timer 1.0.0"]
    );

    // A folder without its build.
    let unbuilt = fixture.path("unbuilt");
    fs::create_dir_all(&unbuilt).expect("mkdir");
    fs::write(
        unbuilt.join("spellbar.json"),
        manifest("acme.unbuilt", "1.0.0", &caps).replace("\"icon\": \"assets/icon.png\",", ""),
    )
    .expect("write");
    let error = fixture
        .market
        .prepare_direct("./unbuilt", fixture.dir.path())
        .expect_err("unbuilt");
    assert!(error.0.contains("dist/"), "{error}");
    assert!(
        fs::read_dir(fixture.path("data/plugins"))
            .expect("plugins")
            .filter_map(Result::ok)
            .all(|child| !child.file_name().to_string_lossy().starts_with('.')),
        "no staging folder is left behind"
    );
}

/// An official catalogue in a folder: `index.json`, its signature, packages and their
/// attestations, signed by `key`.
fn official_folder(root: &Path, key: &TestKey, version: &str, revoked: &serde_json::Value) {
    let packages = root.join("packages");
    fs::create_dir_all(&packages).expect("mkdir");
    let entries: Vec<(String, String)> = plugin_files("", "spellbar.timer", version, &json!({}))
        .into_iter()
        .map(|(path, content)| (path, content.replace("acme.hello", "spellbar.timer")))
        .filter(|(path, _)| !path.starts_with("src/"))
        .collect();
    let borrowed: Vec<(&str, &[u8])> = entries
        .iter()
        .map(|(path, content)| (path.as_str(), content.as_bytes()))
        .collect();
    let bytes = zip_of(&borrowed, true);
    let sha = sha256_hex(&bytes);
    let name = format!("spellbar.timer-{version}.spellbar");
    fs::write(packages.join(&name), &bytes).expect("write");
    let attestation = key.sign(
        &bytes,
        &format!(
            r#"{{"attestation":1,"id":"spellbar.timer","version":"{version}","sha256":"{sha}"}}"#
        ),
    );
    fs::write(packages.join(format!("{name}.minisig")), attestation).expect("write");
    fs::write(root.join("icon.png"), "png").expect("write");
    let generated = format!("2026-12-12T10:00:0{}Z", version.replace('.', "").len() % 10);
    let index = json!({
        "format": 1,
        "marketplace": { "name": "spellbar", "title": "Spellbar", "owner": { "name": "Spellbar" } },
        "generated": generated,
        "plugins": [{
            "id": "spellbar.timer",
            "name": "Timer",
            "version": version,
            "engine": "^1.0.0",
            "icon": "icon.png",
            "source": { "type": "path", "path": "extensions/spellbar.timer" },
            "package": {
                "url": format!("packages/{name}"),
                "sha256": sha,
                "attestation": format!("packages/{name}.minisig")
            }
        }],
        "revoked": revoked
    })
    .to_string();
    fs::write(root.join("index.json"), &index).expect("write");
    let signature = key.sign(
        index.as_bytes(),
        &format!(r#"{{"catalogue":1,"name":"spellbar","generated":"{generated}"}}"#),
    );
    fs::write(root.join("index.json.minisig"), signature).expect("write");
}

#[test]
fn the_official_marketplace_is_signed() {
    let key = TestKey::new(3);
    let root = tempfile::tempdir().expect("tempdir");
    official_folder(root.path(), &key, "1.0.0", &json!([]));
    let official = OfficialSource {
        index_url: root
            .path()
            .join("index.json")
            .to_string_lossy()
            .into_owned(),
        keys: TrustedKeys::parse([key.public().as_str()]).expect("keys"),
    };
    let fixture = Fixture::with_official(official.clone());
    // Nothing is fetched before the store asks.
    assert_eq!(fixture.market.marketplaces()[0].plugins, 0);
    assert!(fixture.market.refresh_due(Duration::ZERO).is_empty());

    fixture.market.refresh(OFFICIAL).expect("refresh");
    let listing = &fixture.market.listings()[0];
    assert_eq!(listing.marketplace, OFFICIAL);
    assert!(listing.icon.is_some());
    let plan = fixture
        .market
        .prepare(OFFICIAL, &id("spellbar.timer"))
        .expect("prepare");
    assert_eq!(plan.trust, Trust::Official);
    assert!(plan.attested);
    fixture.market.commit(plan.token).expect("commit");
    assert!(
        fixture
            .path("data/plugins/spellbar.timer/spellbar.json")
            .is_file()
    );

    // The marketplace revokes the installed version.
    official_folder(
        root.path(),
        &key,
        "1.0.1",
        &json!([{ "id": "spellbar.timer", "versions": "<1.0.1", "reason": "Broken" }]),
    );
    fixture.market.refresh(OFFICIAL).expect("refresh");
    assert_eq!(
        fixture
            .market
            .revoked()
            .get(&id("spellbar.timer"))
            .map(String::as_str),
        Some("Broken")
    );
    // The cached catalogue is checked again after a restart.
    assert_eq!(fixture.reopen(official.clone()).listings().len(), 1);

    // A package that does not match its checksum.
    let package = root.path().join("packages/spellbar.timer-1.0.1.spellbar");
    let mut bytes = fs::read(&package).expect("read");
    bytes.push(0);
    fs::write(&package, bytes).expect("write");
    let error = fixture
        .market
        .prepare(OFFICIAL, &id("spellbar.timer"))
        .expect_err("tampered");
    assert!(error.0.contains("SHA-256"), "{error}");

    // A catalogue signed by another key.
    let other = TestKey::new(4);
    official_folder(root.path(), &other, "1.0.2", &json!([]));
    let error = fixture.market.refresh(OFFICIAL).expect_err("other key");
    assert!(error.0.contains("signature"), "{error}");

    // No key yet.
    let unsigned = Fixture::new();
    let error = unsigned.market.refresh(OFFICIAL).expect_err("no key");
    assert!(error.0.contains("not published"), "{error}");
    // The store says why.
    assert_eq!(unsigned.market.marketplaces()[0].problems, [error.0]);
}

#[test]
fn capability_diffs() {
    fn caps(value: serde_json::Value) -> Capabilities {
        serde_json::from_value(value).expect("capabilities")
    }
    let cases = [
        (
            json!({}),
            json!({ "clipboard": ["write"] }),
            vec!["clipboard"],
            vec![],
        ),
        (
            json!({ "network": ["a.com"] }),
            json!({ "network": ["a.com", "b.com"] }),
            vec!["network"],
            vec![],
        ),
        (
            json!({ "network": ["a.com", "b.com"] }),
            json!({ "network": ["a.com"] }),
            vec![],
            vec![],
        ),
        (
            json!({ "clipboard": ["read"], "ai": true }),
            json!({ "clipboard": ["read", "write"] }),
            vec!["clipboard"],
            vec!["ai"],
        ),
        (
            json!({ "shell": [{ "cmd": "git", "args": "^status$" }] }),
            json!({ "shell": [{ "cmd": "git", "args": ".*" }] }),
            vec!["shell"],
            vec![],
        ),
    ];
    for (granted, declared, added, removed) in cases {
        let diff = capability_diff(&caps(granted.clone()), &caps(declared.clone()));
        let keys: Vec<&str> = diff.added.iter().map(|info| info.key).collect();
        assert_eq!(keys, added, "{granted} -> {declared}");
        assert_eq!(diff.removed, removed, "{granted} -> {declared}");
    }
}

#[test]
fn locations_resolve_against_their_catalogue() {
    assert_eq!(
        resolve_location("https://example.com/ext/index.json", "packages/a.spellbar"),
        "https://example.com/ext/packages/a.spellbar"
    );
    assert_eq!(
        resolve_location(
            "https://example.com/ext/index.json",
            "https://cdn.example.com/a"
        ),
        "https://cdn.example.com/a"
    );
    assert_eq!(
        resolve_location("/cache/acme/index.json", "./assets/icon.png"),
        Path::new("/cache/acme")
            .join("assets")
            .join("icon.png")
            .to_string_lossy()
    );
}

fn theme_file(id: &str, version: &str, text: &str) -> String {
    json!({
        "format": 1,
        "id": id,
        "name": "Midnight",
        "version": version,
        "author": "Acme",
        "description": "Deep blue.",
        "license": "MIT",
        "colors": { "dark": { "panel": "#0c1120", "text": text, "textSecondary": "#9fb0d6", "accent": "#38bdf8" } }
    })
    .to_string()
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one flow from listing to uninstalling"
)]
fn themes_from_a_git_marketplace() {
    let fixture = Fixture::new();
    let repo_path = fixture.path("acme.git");
    let repo = bare_repo(&repo_path);
    let manifest = json!({
        "name": "acme-tools",
        "title": "Acme Tools",
        "owner": { "name": "Acme" },
        "themes": [
            { "id": "acme.midnight", "source": "themes/midnight" },
            { "id": "acme.unreadable", "source": "themes/unreadable" },
            { "id": "acme.missing", "source": "themes/missing" },
            { "id": "acme.other", "source": "themes/midnight" }
        ]
    })
    .to_string();
    let files = |version: &str| -> Vec<(String, String)> {
        vec![
            ("spellbar-marketplace.json".into(), manifest.clone()),
            (
                "themes/midnight/theme.json".into(),
                theme_file("acme.midnight", version, "#e6edff"),
            ),
            ("themes/midnight/README.md".into(), "# Midnight".into()),
            ("themes/midnight/metadata/1.png".into(), "png".into()),
            (
                "themes/unreadable/theme.json".into(),
                theme_file("acme.unreadable", "1.0.0", "#1a1f2e"),
            ),
        ]
    };
    let first = commit(&repo, &files("1.0.0"), "first");
    let url = format!("file://{}", repo_path.display());
    let info = fixture
        .market
        .add_marketplace(&url, Path::new("/"))
        .expect("add");
    // Unreadable text, a missing file and a wrong ID are left out with the reason.
    assert_eq!(info.problems.len(), 3, "{:?}", info.problems);
    assert!(info.problems[0].contains("colors.dark.text: contrast on the panel"));
    assert!(info.problems[1].contains("theme.json is missing"));
    assert!(info.problems[2].contains("has the ID acme.midnight, not acme.other"));

    let listings = fixture.market.theme_listings();
    assert_eq!(listings.len(), 1);
    let listing = &listings[0];
    assert_eq!(listing.entry.id, id("acme.midnight"));
    assert_eq!(listing.entry.appearances, ["dark"]);
    assert_eq!(listing.entry.swatches[0][2], "#38bdf8");
    assert!(listing.installed.is_none());
    let detail = fixture
        .market
        .theme_detail("acme-tools", &id("acme.midnight"))
        .expect("detail");
    assert_eq!(detail.readme.as_deref(), Some("# Midnight"));
    assert_eq!(detail.screenshots.len(), 1);
    assert!(detail.text.contains("\"acme.midnight\""));
    assert!(matches!(detail.trust, Trust::Marketplace { .. }));

    // Install.
    let installed = fixture
        .market
        .install_theme("acme-tools", &id("acme.midnight"))
        .expect("install");
    assert_eq!(installed.version, "1.0.0");
    assert!(installed.file.is_file());
    assert_eq!(
        installed.file,
        fixture.path("data/themes/acme.midnight/theme.json")
    );
    assert!(installed.pinned.starts_with("commit "));
    let lock_file = fixture.broker.plugins_lock();
    let record = &lock_file.themes[&id("acme.midnight")];
    assert_eq!(
        record.resolved.commit.as_deref(),
        Some(first.to_hex().to_string().as_str())
    );
    assert_eq!(
        record.source,
        LockedSource::Git {
            url: repo_path.to_string_lossy().into_owned(),
            reference: None,
            path: Some("themes/midnight".into())
        }
    );
    assert!(fixture.market.theme_listings()[0].installed_here);

    // A newer version is an update.
    commit(&repo, &files("1.1.0"), "second");
    fixture.market.refresh("acme-tools").expect("refresh");
    assert!(fixture.market.theme_listings()[0].update);
    assert_eq!(
        fixture.market.installed_themes()[0].update.as_deref(),
        Some("1.1.0")
    );
    fixture
        .market
        .install_theme("acme-tools", &id("acme.midnight"))
        .expect("update");
    let read = fs::read_to_string(fixture.path("data/themes/acme.midnight/theme.json"))
        .expect("installed file");
    assert!(read.contains("1.1.0"));
    assert!(fixture.market.installed_themes()[0].update.is_none());

    // A catalogue copy that was changed is refused.
    let cached = fixture.path("cache/marketplaces/acme-tools/themes/acme.midnight/theme.json");
    fs::write(&cached, theme_file("acme.midnight", "9.0.0", "#ffffff")).expect("tamper");
    let refused = fixture
        .market
        .install_theme("acme-tools", &id("acme.midnight"))
        .expect_err("tampered");
    assert!(refused.0.contains("SHA-256"), "{refused}");

    // Uninstall, and uninstall with the marketplace.
    fixture
        .market
        .uninstall_theme(&id("acme.midnight"))
        .expect("uninstall");
    assert!(!fixture.path("data/themes/acme.midnight").exists());
    assert!(fixture.market.installed_themes().is_empty());
    assert!(
        fixture
            .market
            .uninstall_theme(&id("acme.midnight"))
            .is_err()
    );
    fixture.market.refresh("acme-tools").expect("refresh");
    fixture
        .market
        .install_theme("acme-tools", &id("acme.midnight"))
        .expect("install again");
    fixture
        .market
        .remove_marketplace("acme-tools", true)
        .expect("remove");
    assert!(fixture.market.installed_themes().is_empty());
    assert!(fixture.market.theme_listings().is_empty());
}

#[test]
fn a_theme_file_by_url_is_checked_against_its_sha256() {
    let fixture = Fixture::new();
    let folder = fixture.path("acme-folder");
    fs::create_dir_all(&folder).expect("mkdir");
    let text = theme_file("acme.midnight", "1.0.0", "#e6edff");
    fs::write(folder.join("midnight.json"), &text).expect("write");
    let sha = sha256_hex(text.as_bytes());
    let manifest = |sha: &str| {
        json!({
            "name": "acme-tools", "title": "Acme Tools", "owner": { "name": "Acme" },
            "themes": [{ "id": "acme.midnight", "source": { "type": "bundle", "url": "midnight.json", "sha256": sha } }]
        })
        .to_string()
    };
    fs::write(
        folder.join("spellbar-marketplace.json"),
        manifest(&"0".repeat(64)),
    )
    .expect("write");
    let info = fixture
        .market
        .add_marketplace("./acme-folder", fixture.dir.path())
        .expect("add");
    assert!(info.problems[0].contains("SHA-256"), "{:?}", info.problems);
    fs::write(folder.join("spellbar-marketplace.json"), manifest(&sha)).expect("write");
    fixture.market.refresh("acme-tools").expect("refresh");
    let installed = fixture
        .market
        .install_theme("acme-tools", &id("acme.midnight"))
        .expect("install");
    assert_eq!(installed.pinned, format!("sha256 {}", &sha[..12]));
}
