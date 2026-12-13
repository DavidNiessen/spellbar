//! Runs the AI evaluation suites against a model and reports pass rates (AI spec §7).
//!
//! ```text
//! spellbar-ai-eval --model ~/models/qwen.gguf                  # every suite, on the sidecar
//! spellbar-ai-eval --model m.gguf --suite tools --suite writing
//! spellbar-ai-eval --provider ollama --provider-model llama3.2
//! spellbar-ai-eval --provider openai --base-url https://api.example.com/v1 \
//!     --provider-model some-model --key-env EXAMPLE_API_KEY --json report.json
//! ```
//!
//! `--min-pass-rate 0.8` exits with 1 when a suite passes fewer of its tasks. `pnpm ai:eval`
//! builds the sidecar and runs this.

use std::path::PathBuf;
use std::process::ExitCode;

use spellbar_ai::eval::{
    self, Answerer, HostAnswerer, ProviderAnswerer, Suite, SuiteReport, TaskResult,
};
use spellbar_ai::ipc::ModelSpec;
use spellbar_ai::providers::{Provider, ProviderKind};
use spellbar_ai::{AiHost, HostConfig};
use spellbar_builtins::ai::eval::{BuiltinPrompts, SUITES};

const USAGE: &str = "\
Usage: spellbar-ai-eval [options]

Model (one of):
  --model <file.gguf>        a model file, run on the sidecar (or SPELLBAR_EVAL_MODEL)
  --provider <kind>          openai, anthropic, ollama or lmStudio
    --base-url <url>         the provider's base URL (default: the kind's)
    --provider-model <name>  the provider's model
    --key-env <VAR>          the environment variable holding the API key

Options:
  --suite <name|file.json>   a suite to run, again for more (default: writing, translation, tools)
  --host <path>              the spellbar-ai-host program (default: next to this one, or SPELLBAR_AI_HOST)
  --context <tokens>         context window (default 4096)
  --threads <n>              CPU threads (default: all)
  --gpu                      offload layers to the GPU
  --max-tokens <n>           longest answer (default 512)
  --seed <n>                 sampling seed (default 7)
  --json <file>              also write the report as JSON
  --min-pass-rate <0..1>     exit with 1 when a suite passes less
  --list                     list the suites and exit
";

#[derive(Debug, Default)]
struct Options {
    model: Option<PathBuf>,
    provider: Option<ProviderKind>,
    base_url: Option<String>,
    provider_model: Option<String>,
    key_env: Option<String>,
    suites: Vec<String>,
    host: Option<PathBuf>,
    context: u32,
    threads: u32,
    gpu: bool,
    max_tokens: u32,
    seed: u32,
    json: Option<PathBuf>,
    min_pass_rate: Option<f64>,
    list: bool,
}

fn parse(args: impl IntoIterator<Item = String>) -> Result<Options, String> {
    let mut options = Options {
        context: 4096,
        max_tokens: 512,
        seed: 7,
        ..Options::default()
    };
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().ok_or_else(|| format!("{name} needs a value"));
        let number = |name: &str, text: String| {
            text.parse::<u32>()
                .map_err(|_| format!("{name} takes a number, not {text}"))
        };
        match arg.as_str() {
            "--model" => options.model = Some(PathBuf::from(value(&arg)?)),
            "--provider" => {
                let kind = value(&arg)?;
                options.provider = Some(
                    ProviderKind::ALL
                        .into_iter()
                        .find(|candidate| {
                            serde_json::to_value(candidate)
                                .ok()
                                .and_then(|value| value.as_str().map(str::to_lowercase))
                                == Some(kind.to_lowercase())
                        })
                        .ok_or_else(|| format!("no provider kind {kind}"))?,
                );
            }
            "--base-url" => options.base_url = Some(value(&arg)?),
            "--provider-model" => options.provider_model = Some(value(&arg)?),
            "--key-env" => options.key_env = Some(value(&arg)?),
            "--suite" => options.suites.push(value(&arg)?),
            "--host" => options.host = Some(PathBuf::from(value(&arg)?)),
            "--context" => options.context = number(&arg, value(&arg)?)?,
            "--threads" => options.threads = number(&arg, value(&arg)?)?,
            "--gpu" => options.gpu = true,
            "--max-tokens" => options.max_tokens = number(&arg, value(&arg)?)?,
            "--seed" => options.seed = number(&arg, value(&arg)?)?,
            "--json" => options.json = Some(PathBuf::from(value(&arg)?)),
            "--min-pass-rate" => {
                let text = value(&arg)?;
                let rate: f64 = text
                    .parse()
                    .ok()
                    .filter(|rate| (0.0..=1.0).contains(rate))
                    .ok_or_else(|| format!("--min-pass-rate is between 0 and 1, not {text}"))?;
                options.min_pass_rate = Some(rate);
            }
            "--list" => options.list = true,
            "-h" | "--help" => return Err(String::new()),
            other => return Err(format!("unknown option {other}")),
        }
    }
    Ok(options)
}

fn load_suites(names: &[String]) -> Result<Vec<Suite>, String> {
    let names: Vec<String> = if names.is_empty() {
        SUITES.iter().map(|(name, _)| (*name).to_owned()).collect()
    } else {
        names.to_vec()
    };
    names
        .iter()
        .map(|name| {
            let text = match SUITES.iter().find(|(known, _)| known == name) {
                Some((_, text)) => (*text).to_owned(),
                None => std::fs::read_to_string(name)
                    .map_err(|error| format!("{name}: no such suite ({error})"))?,
            };
            Suite::parse(&text).map_err(|error| format!("{name}: {error}"))
        })
        .collect()
}

fn host_program(options: &Options) -> PathBuf {
    if let Some(host) = &options.host {
        return host.clone();
    }
    if let Some(host) = std::env::var_os("SPELLBAR_AI_HOST") {
        return PathBuf::from(host);
    }
    let name = format!("spellbar-ai-host{}", std::env::consts::EXE_SUFFIX);
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(&name)))
        .unwrap_or_else(|| PathBuf::from(name))
}

fn answerer(options: &Options) -> Result<Box<dyn Answerer>, String> {
    if let Some(kind) = options.provider {
        let model = options
            .provider_model
            .clone()
            .ok_or("--provider needs --provider-model")?;
        let key = match &options.key_env {
            Some(var) => Some(std::env::var(var).map_err(|_| format!("{var} is not set"))?),
            None => None,
        };
        let provider = Provider {
            id: "eval".into(),
            name: kind.title().into(),
            kind,
            base_url: options
                .base_url
                .clone()
                .unwrap_or_else(|| kind.default_base_url().into()),
            model,
        };
        if let Some(problem) = provider.problem() {
            return Err(problem);
        }
        return Ok(Box::new(ProviderAnswerer::new(provider, key)));
    }
    let model = options
        .model
        .clone()
        .or_else(|| std::env::var_os("SPELLBAR_EVAL_MODEL").map(PathBuf::from))
        .ok_or("name a model: --model <file.gguf> or --provider")?;
    if !model.is_file() {
        return Err(format!("{}: no such model file", model.display()));
    }
    let host = AiHost::new(HostConfig::new(host_program(options)));
    Ok(Box::new(HostAnswerer::new(
        host,
        ModelSpec {
            path: model,
            context_length: options.context,
            threads: options.threads,
            gpu: options.gpu,
        },
        options.max_tokens,
    )))
}

fn main() -> ExitCode {
    let options = match parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(error) => {
            if !error.is_empty() {
                eprintln!("{error}\n");
            }
            eprint!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    let suites = match load_suites(&options.suites) {
        Ok(suites) => suites,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(2);
        }
    };
    if options.list {
        for suite in &suites {
            println!(
                "{:<12} {:>3} tasks  {}",
                suite.suite,
                suite.tasks.len(),
                suite.description
            );
        }
        return ExitCode::SUCCESS;
    }
    let answerer = match answerer(&options) {
        Ok(answerer) => answerer,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(2);
        }
    };
    let mut reports: Vec<SuiteReport> = Vec::new();
    for suite in &suites {
        eprintln!("{} ({} tasks)", suite.suite, suite.tasks.len());
        let report = eval::run(
            suite,
            answerer.as_ref(),
            &BuiltinPrompts,
            options.seed,
            &mut |task: &TaskResult| {
                eprintln!(
                    "  {} {:<36} {:>6} ms",
                    if task.passed { "pass" } else { "FAIL" },
                    task.id,
                    task.millis
                );
            },
        );
        reports.push(report);
    }
    println!("\n{}", eval::summary(&answerer.name(), &reports));
    if let Some(path) = &options.json {
        let json = serde_json::json!({ "model": answerer.name(), "suites": reports });
        if let Err(error) = std::fs::write(
            path,
            serde_json::to_string_pretty(&json).unwrap_or_default(),
        ) {
            eprintln!("{}: {error}", path.display());
            return ExitCode::from(2);
        }
    }
    if let Some(minimum) = options.min_pass_rate
        && reports.iter().any(|report| report.pass_rate < minimum)
    {
        eprintln!(
            "A suite passed less than {:.0}% of its tasks.",
            minimum * 100.0
        );
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(text: &str) -> Vec<String> {
        text.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn reads_the_options() {
        let options = parse(args(
            "--provider lmstudio --provider-model m --suite tools --min-pass-rate 0.5 --gpu",
        ))
        .expect("options");
        assert_eq!(options.provider, Some(ProviderKind::LmStudio));
        assert_eq!(options.suites, ["tools"]);
        assert_eq!(options.min_pass_rate, Some(0.5));
        assert!(options.gpu);
        assert!(parse(args("--min-pass-rate 2")).is_err());
        assert!(parse(args("--provider nope")).is_err());
        assert!(parse(args("--context")).is_err());
        assert_eq!(parse(args("--help")).expect_err("help"), "");
    }

    #[test]
    fn loads_the_suites_by_name() {
        let suites = load_suites(&[]).expect("suites");
        let names: Vec<&str> = suites.iter().map(|suite| suite.suite.as_str()).collect();
        assert_eq!(names, ["writing", "translation", "tools"]);
        assert!(load_suites(&["nope".into()]).is_err());
    }
}
