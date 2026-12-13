//! `schemas/workflow.v1.json` against the workflow checks: the example workflows pass both,
//! and mistakes the schema can express fail both.

use std::sync::LazyLock;

use serde_json::Value;

use crate::{Severity, compile, spec};

static SCHEMA: LazyLock<jsonschema::Validator> = LazyLock::new(|| {
    let schema: Value =
        serde_json::from_str(include_str!("../../../schemas/workflow.v1.json")).expect("JSON");
    jsonschema::options()
        .should_validate_formats(true)
        .build(&schema)
        .expect("the schema compiles")
});

/// The document a TOML reader makes of `text`, as editors check it.
fn document(text: &str) -> Value {
    toml_edit::de::from_str(text).expect("TOML")
}

fn schema_errors(text: &str) -> Vec<String> {
    SCHEMA
        .iter_errors(&document(text))
        .map(|error| format!("{} at {}", error, error.instance_path()))
        .collect()
}

fn app_errors(text: &str) -> Vec<String> {
    match spec::parse(text) {
        Ok(spec) => compile(&spec)
            .1
            .into_iter()
            .filter(|problem| problem.severity == Severity::Error)
            .map(|problem| problem.to_string())
            .collect(),
        Err(error) => vec![error.to_string()],
    }
}

#[test]
fn the_example_workflows_are_valid() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/workflows");
    let mut seen = 0;
    for entry in std::fs::read_dir(&folder).expect("examples/workflows") {
        let path = entry.expect("entry").path();
        if path.extension().is_none_or(|extension| extension != "toml") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("read");
        assert_eq!(
            schema_errors(&text),
            Vec::<String>::new(),
            "{}",
            path.display()
        );
        assert_eq!(
            app_errors(&text),
            Vec::<String>::new(),
            "{}",
            path.display()
        );
        seen += 1;
    }
    assert!(seen >= 5, "only {seen} examples");
}

#[test]
fn the_schema_and_the_app_reject_the_same_mistakes() {
    let base = "name = \"x\"\n";
    let step = "[[steps]]\ntype = \"hud\"\n";
    let cases = [
        ("no steps", base.to_owned()),
        ("no name", step.to_owned()),
        (
            "a hotkey trigger without a hotkey",
            format!("{base}[[triggers]]\ntype = \"hotkey\"\n{step}"),
        ),
        (
            "a schedule with two kinds",
            format!(
                "{base}[[triggers]]\ntype = \"schedule\"\nevery = \"5m\"\ncron = \"* * * * *\"\n{step}"
            ),
        ),
        (
            "a schedule on a day that is not one",
            format!(
                "{base}[[triggers]]\ntype = \"schedule\"\nat = \"09:00\"\ndays = [\"someday\"]\n{step}"
            ),
        ),
        (
            "a file trigger without a folder",
            format!("{base}[[triggers]]\ntype = \"file\"\n{step}"),
        ),
        (
            "a script with both a file and a command line",
            format!("{base}[[steps]]\ntype = \"script\"\npath = \"a.sh\"\nshell = \"ls\"\n"),
        ),
        (
            "an unknown text operation",
            format!("{base}[[steps]]\ntype = \"text\"\nop = \"shout\"\n"),
        ),
        (
            "a regex step without a pattern",
            format!("{base}[[steps]]\ntype = \"regex\"\n"),
        ),
        (
            "a filter in a regex mode",
            format!("{base}[[steps]]\ntype = \"filter\"\npattern = \"x\"\nmode = \"replace\"\n"),
        ),
        (
            "an unknown step type",
            format!("{base}[[steps]]\ntype = \"teleport\"\n"),
        ),
        (
            "an unknown condition test",
            format!("{base}[[steps]]\ntype = \"condition\"\ncondition = {{ op = \"is-nice\" }}\n"),
        ),
    ];
    for (what, text) in cases {
        assert!(
            !schema_errors(&text).is_empty(),
            "the schema accepts {what}"
        );
        assert!(!app_errors(&text).is_empty(), "the app accepts {what}");
    }
}
