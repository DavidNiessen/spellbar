//! Spellbar's performance harness (`pnpm perf`): measures root search latency over a large
//! synthetic corpus, the engine's start and memory, and with `--app` the real app's cold
//! start, bar show time and idle memory, then checks them against `budgets.toml` and, with
//! `--baseline`, against an earlier run. Exits with 1 when a budget is broken or a metric
//! regressed, so CI fails.
//!
//! ```text
//! spellbar-perf [--quick] [--app PATH] [--shows N] [--budgets PATH] [--baseline PATH] [--json PATH]
//! ```

mod app;
mod budgets;
mod corpus;
mod engine;
mod report;
mod stats;

use std::path::PathBuf;
use std::process::ExitCode;

use budgets::Budgets;
use report::Report;

/// The budgets of `docs/spec/product.md` §7, as the harness measures them.
const BUDGETS: &str = include_str!("../budgets.toml");

const USAGE: &str = "\
usage: spellbar-perf [OPTIONS]

  --quick            fewer samples and a smaller corpus (a smoke test, not a measurement)
  --app PATH         also start the app at PATH and measure it (Linux, needs a display)
  --shows N          how often to show the bar with --app (default 30)
  --budgets PATH     a budgets file instead of the built-in one
  --baseline PATH    a report of an earlier run (--json) to check for regressions
  --json PATH        write the report as JSON";

#[derive(Debug, Default, PartialEq)]
struct Options {
    quick: bool,
    app: Option<PathBuf>,
    shows: usize,
    budgets: Option<PathBuf>,
    baseline: Option<PathBuf>,
    json: Option<PathBuf>,
}

fn parse(arguments: impl IntoIterator<Item = String>) -> Result<Options, String> {
    let mut options = Options {
        shows: 30,
        ..Options::default()
    };
    let mut arguments = arguments.into_iter();
    while let Some(argument) = arguments.next() {
        let mut value = || {
            arguments
                .next()
                .ok_or_else(|| format!("{argument} needs a value"))
        };
        match argument.as_str() {
            "--quick" => options.quick = true,
            "--app" => options.app = Some(value()?.into()),
            "--shows" => {
                options.shows = value()?
                    .parse()
                    .map_err(|_| "--shows needs a number".to_owned())?;
            }
            "--budgets" => options.budgets = Some(value()?.into()),
            "--baseline" => options.baseline = Some(value()?.into()),
            "--json" => options.json = Some(value()?.into()),
            "-h" | "--help" => return Err(String::new()),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(options)
}

fn read(path: &PathBuf) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))
}

fn run(options: &Options) -> Result<bool, String> {
    let budgets = match &options.budgets {
        Some(path) => Budgets::parse(&read(path)?)?,
        None => Budgets::parse(BUDGETS)?,
    };
    // A missing baseline (the first run on master) is no failure.
    let baseline: Option<Report> = match &options.baseline {
        Some(path) if path.exists() => Some(
            serde_json::from_str(&read(path)?)
                .map_err(|error| format!("{}: {error}", path.display()))?,
        ),
        Some(path) => {
            eprintln!("no baseline at {}; checking budgets only", path.display());
            None
        }
        None => None,
    };
    if cfg!(debug_assertions) && !options.quick {
        eprintln!("warning: a debug build; measure with `cargo run --release`");
    }
    let mut metrics = engine::measure(options.quick);
    if let Some(binary) = &options.app {
        metrics.extend(app::measure(binary, options.shows)?);
    }
    let report = Report::check(metrics, &budgets, baseline.as_ref());
    print!("{}", report.table(&budgets, baseline.as_ref()));
    if let Some(path) = &options.json {
        let json = serde_json::to_string_pretty(&report).map_err(|error| error.to_string())?;
        std::fs::write(path, json).map_err(|error| format!("{}: {error}", path.display()))?;
    }
    Ok(report.failures.is_empty())
}

fn main() -> ExitCode {
    let options = match parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(error) => {
            if !error.is_empty() {
                eprintln!("spellbar-perf: {error}");
            }
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match run(&options) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("spellbar-perf: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arguments(list: &[&str]) -> Vec<String> {
        list.iter().map(|&argument| argument.to_owned()).collect()
    }

    #[test]
    fn parses_options() {
        let options =
            parse(arguments(&["--quick", "--app", "/bin/app", "--shows", "5"])).expect("options");
        assert!(options.quick);
        assert_eq!(options.app, Some(PathBuf::from("/bin/app")));
        assert_eq!(options.shows, 5);
        assert!(parse(arguments(&["--shows", "many"])).is_err());
        assert!(parse(arguments(&["--json"])).is_err());
        assert!(parse(arguments(&["--fast"])).is_err());
    }

    #[test]
    fn a_quick_run_measures_the_engine_within_budget() {
        let report = Report::check(
            engine::measure(true),
            &Budgets::parse(BUDGETS).expect("budgets"),
            None,
        );
        for name in [
            "search-keystroke-10k-p95-ms",
            "engine-ready-10k-ms",
            "engine-memory-100k-mb",
        ] {
            assert!(
                report.metrics.iter().any(|metric| metric.name == name),
                "{name} is measured"
            );
        }
    }
}
