//! The values users give plugins' preferences (extensions spec, section 2.3).
//!
//! Values live in `plugin-preferences.json` in the data folder, by plugin and by scope (the
//! plugin itself, or one command). `password` values never go there: they are kept by a
//! [`SecretStore`], the OS keychain in the app. A command whose required preferences have no
//! value opens an onboarding form first ([`OnboardingForm`]); Settings › Extensions edits
//! the same values.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::{Map, Value};
use spellbar_core::protocol::{
    Checkbox, Dropdown, FilePicker, FormField, FormValue, FormValues, FormView, TextField,
};
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, ActionSpec, DropdownOption, FormErrors, Outcome,
    View, ViewController, ViewNotifier,
};
use spellbar_plugin::manifest::{Preference, PreferenceType};
use spellbar_plugin::{Package, PluginId};

/// Where `password` preferences are kept.
pub trait SecretStore: Send + Sync {
    /// The secret named `name`.
    fn get(&self, name: &str) -> Result<Option<String>, String>;
    /// Stores a secret, replacing an earlier one.
    fn set(&self, name: &str, value: &str) -> Result<(), String>;
    /// Deletes a secret; deleting a missing one succeeds.
    fn delete(&self, name: &str) -> Result<(), String>;
}

/// Secrets kept in memory, for tests and systems without a keychain.
#[derive(Debug, Default)]
pub struct MemorySecrets(Mutex<BTreeMap<String, String>>);

impl SecretStore for MemorySecrets {
    fn get(&self, name: &str) -> Result<Option<String>, String> {
        Ok(lock(&self.0).get(name).cloned())
    }
    fn set(&self, name: &str, value: &str) -> Result<(), String> {
        lock(&self.0).insert(name.to_owned(), value.to_owned());
        Ok(())
    }
    fn delete(&self, name: &str) -> Result<(), String> {
        lock(&self.0).remove(name);
        Ok(())
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// File name of the values in the data folder.
pub const PREFERENCES_FILE: &str = "plugin-preferences.json";

/// Plugin preferences, by plugin, then scope (`""` for the plugin, else a command's name),
/// then name.
type Values = BTreeMap<String, BTreeMap<String, BTreeMap<String, Value>>>;

/// The values users set, and the secrets.
pub struct PreferenceStore {
    path: PathBuf,
    values: Mutex<Values>,
    secrets: Arc<dyn SecretStore>,
}

impl std::fmt::Debug for PreferenceStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreferenceStore")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

/// A preference of a plugin with where it belongs.
#[derive(Debug, Clone, PartialEq)]
pub struct Scoped<'a> {
    /// `None` for the plugin, else the command's name.
    pub command: Option<&'a str>,
    /// The preference.
    pub preference: &'a Preference,
}

/// The preferences of `package` that apply to `command`: the plugin's, then the command's.
pub fn applicable<'a>(package: &'a Package, command: Option<&'a str>) -> Vec<Scoped<'a>> {
    let manifest = &package.manifest;
    let mut out: Vec<Scoped<'a>> = manifest
        .preferences
        .iter()
        .map(|preference| Scoped {
            command: None,
            preference,
        })
        .collect();
    let Some(name) = command else {
        return out;
    };
    // A widget runs as `widget:<name>`, with the widget's own preferences.
    let own = match name.strip_prefix(super::widgets::RUN_PREFIX) {
        Some(widget) => manifest.widget(widget).map(|widget| &widget.preferences),
        None => manifest.command(name).map(|command| &command.preferences),
    };
    if let Some(own) = own {
        out.extend(own.iter().map(|preference| Scoped {
            command: Some(name),
            preference,
        }));
    }
    out
}

fn secret_name(plugin: &PluginId, command: Option<&str>, name: &str) -> String {
    format!("plugin/{plugin}/{}/{name}", command.unwrap_or(""))
}

impl PreferenceStore {
    /// The values in `path`, with secrets in `secrets`.
    pub fn open(path: impl Into<PathBuf>, secrets: Arc<dyn SecretStore>) -> Self {
        let path = path.into();
        let values = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|error| {
                log::warn!("{}: {error}; starting without values", path.display());
                Values::new()
            }),
            Err(_) => Values::new(),
        };
        Self {
            path,
            values: Mutex::new(values),
            secrets,
        }
    }

    /// The value the user set, if any; for `password`, whether one is set is all that is
    /// returned (`true`), never the secret.
    pub fn stored(&self, plugin: &PluginId, scoped: &Scoped<'_>) -> Option<Value> {
        let name = &scoped.preference.name;
        if scoped.preference.kind == PreferenceType::Password {
            return self
                .secret(plugin, scoped.command, name)
                .map(|_| Value::Bool(true));
        }
        lock(&self.values)
            .get(plugin.as_str())
            .and_then(|scopes| scopes.get(scoped.command.unwrap_or("")))
            .and_then(|values| values.get(name))
            .cloned()
    }

    fn secret(&self, plugin: &PluginId, command: Option<&str>, name: &str) -> Option<String> {
        match self.secrets.get(&secret_name(plugin, command, name)) {
            Ok(secret) => secret.filter(|secret| !secret.is_empty()),
            Err(error) => {
                log::warn!("cannot read a plugin secret: {error}");
                None
            }
        }
    }

    /// The value a preference has: the user's, else its default, else `null`.
    pub fn value(&self, plugin: &PluginId, scoped: &Scoped<'_>) -> Value {
        if scoped.preference.kind == PreferenceType::Password {
            return self
                .secret(plugin, scoped.command, &scoped.preference.name)
                .map_or(Value::Null, Value::String);
        }
        self.stored(plugin, scoped)
            .or_else(|| scoped.preference.default.clone())
            .unwrap_or(match scoped.preference.kind {
                PreferenceType::Checkbox => Value::Bool(false),
                _ => Value::Null,
            })
    }

    /// The values the plugin reads with `getPreferenceValues()` while `command` runs.
    pub fn values(&self, package: &Package, command: Option<&str>) -> Value {
        let plugin = &package.manifest.id;
        let map: Map<String, Value> = applicable(package, command)
            .iter()
            .map(|scoped| (scoped.preference.name.clone(), self.value(plugin, scoped)))
            .collect();
        Value::Object(map)
    }

    /// Required preferences of `command` that have no value.
    pub fn missing<'a>(&self, package: &'a Package, command: Option<&'a str>) -> Vec<Scoped<'a>> {
        let plugin = &package.manifest.id;
        applicable(package, command)
            .into_iter()
            .filter(|scoped| {
                scoped.preference.required
                    && scoped.preference.kind != PreferenceType::Checkbox
                    && match self.value(plugin, scoped) {
                        Value::Null => true,
                        Value::String(text) => text.trim().is_empty(),
                        _ => false,
                    }
            })
            .collect()
    }

    /// Sets a value the user entered, checked against the preference's type. An empty text
    /// clears the value (and deletes a secret).
    pub fn set(&self, plugin: &PluginId, scoped: &Scoped<'_>, value: Value) -> Result<(), String> {
        let preference = scoped.preference;
        let value = check(preference, value)?;
        if preference.kind == PreferenceType::Password {
            let name = secret_name(plugin, scoped.command, &preference.name);
            return match value.as_str() {
                Some(secret) if !secret.is_empty() => self.secrets.set(&name, secret),
                _ => self.secrets.delete(&name),
            };
        }
        let mut values = lock(&self.values);
        let scope = values
            .entry(plugin.to_string())
            .or_default()
            .entry(scoped.command.unwrap_or("").to_owned())
            .or_default();
        if value.is_null() {
            scope.remove(&preference.name);
        } else {
            scope.insert(preference.name.clone(), value);
        }
        self.save(&values).map_err(|error| error.to_string())
    }

    fn save(&self, values: &Values) -> io::Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_vec_pretty(values).map_err(io::Error::other)?;
        let temporary = self.path.with_extension("json.tmp");
        {
            let mut out = fs::File::create(&temporary)?;
            out.write_all(&json)?;
            out.sync_all()?;
        }
        fs::rename(&temporary, &self.path)
    }
}

/// Checks a value for a preference; `null` (or an empty text) clears it.
fn check(preference: &Preference, value: Value) -> Result<Value, String> {
    let title = &preference.title;
    match (&preference.kind, value) {
        (_, Value::Null) => Ok(Value::Null),
        (PreferenceType::Checkbox, Value::Bool(flag)) => Ok(Value::Bool(flag)),
        (PreferenceType::Checkbox, _) => Err(format!("{title} must be on or off")),
        (PreferenceType::Number, Value::Number(number)) => Ok(Value::Number(number)),
        (PreferenceType::Number, Value::String(text)) if text.trim().is_empty() => Ok(Value::Null),
        (PreferenceType::Number, Value::String(text)) => text
            .trim()
            .parse::<f64>()
            .ok()
            .and_then(serde_json::Number::from_f64)
            .map(Value::Number)
            .ok_or_else(|| format!("{title} must be a number")),
        (PreferenceType::Number, _) => Err(format!("{title} must be a number")),
        (PreferenceType::Dropdown, Value::String(text)) if text.is_empty() => Ok(Value::Null),
        (PreferenceType::Dropdown, Value::String(text)) => {
            if preference.options.iter().any(|option| option.value == text) {
                Ok(Value::String(text))
            } else {
                Err(format!("{title} must be one of its options"))
            }
        }
        (_, Value::String(text)) if text.is_empty() => Ok(Value::Null),
        (_, Value::String(text)) if text.chars().count() <= 10_000 => Ok(Value::String(text)),
        (_, _) => Err(format!("{title} must be a short text")),
    }
}

/// The form field of a preference, starting with `value`.
pub fn field(id: &str, scoped: &Scoped<'_>, value: &Value, has_secret: bool) -> FormField {
    let preference = scoped.preference;
    let info = preference.description.clone();
    let text = || match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        _ => String::new(),
    };
    let mut text_field = TextField::new(id, &preference.title);
    text_field.info.clone_from(&info);
    text_field.placeholder.clone_from(&preference.placeholder);
    text_field.required = preference.required;
    match preference.kind {
        PreferenceType::Password => {
            if has_secret {
                text_field.placeholder = Some("Set; type to replace".into());
                text_field.required = false;
            }
            FormField::PasswordField(text_field)
        }
        PreferenceType::Checkbox => {
            let mut checkbox = Checkbox::new(
                id,
                &preference.title,
                preference
                    .label
                    .clone()
                    .unwrap_or_else(|| preference.title.clone()),
            )
            .checked(value.as_bool().unwrap_or(false));
            checkbox.info = info;
            checkbox.into()
        }
        PreferenceType::Dropdown => {
            let options = preference
                .options
                .iter()
                .map(|option| DropdownOption::new(&option.value, &option.title))
                .collect();
            let mut dropdown = Dropdown::new(id, &preference.title, options).with_value(text());
            if !preference.required {
                dropdown = dropdown.with_placeholder("None");
            }
            if let Some(info) = info {
                dropdown = dropdown.with_info(info);
            }
            dropdown.required = preference.required;
            dropdown.into()
        }
        PreferenceType::File | PreferenceType::Directory => {
            let mut picker = FilePicker::new(id, &preference.title).with_value(
                Some(text())
                    .filter(|path| !path.is_empty())
                    .into_iter()
                    .collect(),
            );
            if preference.kind == PreferenceType::Directory {
                picker = picker.directories();
            }
            picker.info = info;
            picker.required = preference.required;
            picker.into()
        }
        _ => {
            text_field.default_value = text();
            FormField::TextField(text_field)
        }
    }
}

/// The field ID of a preference in a form that may show plugin and command preferences.
pub fn field_id(scoped: &Scoped<'_>) -> String {
    match scoped.command {
        Some(command) => format!("{command}:{}", scoped.preference.name),
        None => scoped.preference.name.clone(),
    }
}

/// Stores what a preferences form submitted; errors per field.
pub fn save_form(
    store: &PreferenceStore,
    package: &Package,
    command: Option<&str>,
    values: &FormValues,
) -> Result<(), FormErrors> {
    let plugin = &package.manifest.id;
    let mut errors = FormErrors::new();
    for scoped in applicable(package, command) {
        let id = field_id(&scoped);
        let value = match values.get(&id) {
            Some(FormValue::Bool(flag)) => Value::Bool(*flag),
            Some(FormValue::Text(text)) => Value::String(text.clone()),
            // A file or folder preference holds one path.
            Some(FormValue::List(paths)) if paths.len() <= 1 => {
                Value::String(paths.first().cloned().unwrap_or_default())
            }
            _ => continue,
        };
        let has_secret = scoped.preference.kind == PreferenceType::Password
            && store.stored(plugin, &scoped).is_some();
        // An empty password field keeps the secret that is set.
        if has_secret && value.as_str().is_some_and(str::is_empty) {
            continue;
        }
        if scoped.preference.required && value.as_str().is_some_and(|text| text.trim().is_empty()) {
            errors = errors.with_field(&id, format!("{} is required", scoped.preference.title));
            continue;
        }
        if let Err(message) = store.set(plugin, &scoped, value) {
            errors = errors.with_field(&id, message);
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

/// The preferences form of a plugin and one of its commands, as a protocol form.
pub fn form(store: &PreferenceStore, package: &Package, command: Option<&str>) -> FormView {
    let fields = fields(store, package, &applicable(package, command));
    FormView::new(fields, vec![ActionSpec::new(SAVE, "Save and Continue")])
}

/// The preferences of the plugin alone (`None`) or of one command alone, for the settings.
pub fn settings_form(
    store: &PreferenceStore,
    package: &Package,
    command: Option<&str>,
) -> FormView {
    let scope = applicable(package, command)
        .into_iter()
        .filter(|scoped| scoped.command == command)
        .collect::<Vec<_>>();
    FormView::new(
        fields(store, package, &scope),
        vec![ActionSpec::new(SAVE, "Save")],
    )
}

fn fields(store: &PreferenceStore, package: &Package, scope: &[Scoped<'_>]) -> Vec<FormField> {
    let plugin = &package.manifest.id;
    scope
        .iter()
        .map(|scoped| {
            let has_secret = scoped.preference.kind == PreferenceType::Password
                && store.stored(plugin, scoped).is_some();
            let value = if scoped.preference.kind == PreferenceType::Password {
                Value::Null
            } else {
                store.value(plugin, scoped)
            };
            field(&field_id(scoped), scoped, &value, has_secret)
        })
        .collect()
}

const SAVE: &str = "save";

/// Runs the command once its preferences are saved; what it returns replaces the form.
pub type Continue = Box<dyn FnMut() -> Outcome + Send>;

/// Asks for the preferences a command needs before its first run, then runs it. A view the
/// command opens takes the form's place.
pub struct OnboardingForm {
    store: Arc<PreferenceStore>,
    package: Arc<Package>,
    command: String,
    title: String,
    run: Continue,
    /// The command's view, once it opened.
    inner: Option<Box<dyn ViewController>>,
    notifier: Option<ViewNotifier>,
}

impl std::fmt::Debug for OnboardingForm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OnboardingForm")
            .field("plugin", &self.package.manifest.id)
            .field("command", &self.command)
            .finish_non_exhaustive()
    }
}

impl OnboardingForm {
    /// The form for `command` of `package`, which runs `run` when the values are saved.
    pub fn new(
        store: Arc<PreferenceStore>,
        package: Arc<Package>,
        command: &str,
        title: &str,
        run: Continue,
    ) -> Self {
        Self {
            store,
            package,
            command: command.to_owned(),
            title: title.to_owned(),
            run,
            inner: None,
            notifier: None,
        }
    }
}

impl ViewController for OnboardingForm {
    fn title(&self) -> String {
        self.title.clone()
    }

    fn render(&mut self, query: &str) -> View {
        if let Some(inner) = &mut self.inner {
            return inner.render(query);
        }
        let manifest = &self.package.manifest;
        let mut form = form(&self.store, &self.package, Some(&self.command));
        form.description = Some(format!(
            "{} needs these settings before {} can run. You can change them later in \
             Settings › Extensions.",
            manifest.name, self.title
        ));
        form.into()
    }

    fn perform(
        &mut self,
        item_id: &str,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        if let Some(inner) = &mut self.inner {
            return inner.perform(item_id, action_id, context);
        }
        if action_id != SAVE {
            return Err(ActionError::Unsupported {
                item: item_id.to_owned(),
                action: action_id.to_owned(),
            });
        }
        let values = context.form.clone().unwrap_or_default();
        if let Err(errors) = save_form(&self.store, &self.package, Some(&self.command), &values) {
            return Ok(ActionOutcome::Invalid { errors }.into());
        }
        let still = self.store.missing(&self.package, Some(&self.command));
        if let Some(missing) = still.first() {
            let errors = FormErrors::new().with_field(
                field_id(missing),
                format!("{} is required", missing.preference.title),
            );
            return Ok(ActionOutcome::Invalid { errors }.into());
        }
        match (self.run)() {
            Outcome::Push(mut controller) => {
                if let Some(notifier) = &self.notifier {
                    controller.attach(notifier.clone());
                }
                self.inner = Some(controller);
                Ok(Outcome::Refresh)
            }
            other => Ok(other),
        }
    }

    fn set_dropdown(&mut self, value: &str) {
        if let Some(inner) = &mut self.inner {
            inner.set_dropdown(value);
        }
    }

    fn attach(&mut self, notifier: ViewNotifier) {
        self.notifier = Some(notifier);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn package(dir: &std::path::Path) -> Package {
        fs::write(
            dir.join("spellbar.json"),
            json!({
                "id": "acme.issues", "name": "Issues", "version": "1.0.0", "description": "x",
                "author": "acme", "engine": "^1.0.0",
                "preferences": [
                    { "name": "token", "type": "password", "title": "Token", "required": true },
                    { "name": "owner", "type": "text", "title": "Owner", "default": "ada" },
                    { "name": "limit", "type": "number", "title": "Limit" },
                    { "name": "sort", "type": "dropdown", "title": "Sort", "required": true,
                      "options": [{ "value": "new", "title": "Newest" }, { "value": "old", "title": "Oldest" }] }
                ],
                "commands": [{
                    "name": "search", "title": "Search", "mode": "view",
                    "preferences": [{ "name": "closed", "type": "checkbox", "title": "Closed", "label": "Show closed" }]
                }, {
                    "name": "export", "title": "Export", "mode": "no-view",
                    "preferences": [{ "name": "folder", "type": "directory", "title": "Folder" }]
                }]
            })
            .to_string(),
        )
        .expect("write");
        fs::create_dir_all(dir.join("dist")).expect("mkdir");
        for command in ["search", "export"] {
            fs::write(
                dir.join(format!("dist/{command}.js")),
                "export default () => null;",
            )
            .expect("write");
        }
        Package::load(dir).expect("package")
    }

    #[test]
    fn values_defaults_secrets_and_missing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let package = package(dir.path());
        let secrets = Arc::new(MemorySecrets::default());
        let path = dir.path().join("data").join(PREFERENCES_FILE);
        let store = PreferenceStore::open(&path, secrets.clone());
        let plugin = &package.manifest.id;
        let missing: Vec<&str> = store
            .missing(&package, Some("search"))
            .iter()
            .map(|scoped| scoped.preference.name.as_str())
            .collect();
        assert_eq!(missing, ["token", "sort"]);
        assert_eq!(
            store.values(&package, Some("search")),
            json!({ "token": null, "owner": "ada", "limit": null, "sort": null, "closed": false })
        );

        let values = FormValues::new()
            .with("token", "s3cret")
            .with("owner", "grace")
            .with("limit", "x")
            .with("sort", "old")
            .with("search:closed", true);
        let errors = save_form(&store, &package, Some("search"), &values).expect_err("limit");
        assert_eq!(errors.field("limit"), Some("Limit must be a number"));
        save_form(
            &store,
            &package,
            Some("search"),
            &values.with("limit", "20"),
        )
        .expect("saved");
        assert!(store.missing(&package, Some("search")).is_empty());
        // The secret is in the secret store, not in the file.
        let file = fs::read_to_string(&path).expect("file");
        assert!(!file.contains("s3cret"), "{file}");
        assert_eq!(
            secrets
                .get("plugin/acme.issues//token")
                .expect("secret")
                .as_deref(),
            Some("s3cret")
        );
        let reopened = PreferenceStore::open(&path, secrets);
        assert_eq!(
            reopened.values(&package, Some("search")),
            json!({ "token": "s3cret", "owner": "grace", "limit": 20.0, "sort": "old", "closed": true })
        );
        // An empty password keeps the secret; clearing a text restores the default.
        save_form(
            &reopened,
            &package,
            None,
            &FormValues::new().with("token", "").with("owner", ""),
        )
        .expect("saved");
        let values = reopened.values(&package, None);
        assert_eq!(values["token"], "s3cret");
        assert_eq!(values["owner"], "ada");
        let scoped = applicable(&package, None);
        assert!(reopened.set(plugin, &scoped[3], json!("sideways")).is_err());
    }

    #[test]
    fn the_form_lists_every_preference() {
        let dir = tempfile::tempdir().expect("tempdir");
        let package = package(dir.path());
        let store = PreferenceStore::open(
            dir.path().join("p.json"),
            Arc::new(MemorySecrets::default()),
        );
        let form = form(&store, &package, Some("search"));
        let ids: Vec<&str> = form.inputs().filter_map(FormField::id).collect();
        assert_eq!(ids, ["token", "owner", "limit", "sort", "search:closed"]);
        assert!(matches!(form.fields[0], FormField::PasswordField(ref f) if f.required));
    }

    #[test]
    fn folder_preferences_are_picked_with_the_file_picker() {
        let dir = tempfile::tempdir().expect("tempdir");
        let package = package(dir.path());
        let store = PreferenceStore::open(
            dir.path().join("p.json"),
            Arc::new(MemorySecrets::default()),
        );
        let form = settings_form(&store, &package, Some("export"));
        let Some(FormField::FilePicker(picker)) = form.inputs().next() else {
            panic!("a file picker: {form:?}")
        };
        assert!(picker.directories && !picker.multiple);
        assert!(picker.default_value.is_empty());
        let values = FormValues::new().with("export:folder", vec!["/home/ada/Exports".to_owned()]);
        save_form(&store, &package, Some("export"), &values).expect("saved");
        assert_eq!(
            store.values(&package, Some("export"))["folder"],
            "/home/ada/Exports"
        );
        let form = settings_form(&store, &package, Some("export"));
        let Some(FormField::FilePicker(picker)) = form.inputs().next() else {
            panic!("a file picker")
        };
        assert_eq!(picker.default_value, ["/home/ada/Exports"]);
    }
}
