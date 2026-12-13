//! Measurements, and how they compare with the budgets and an earlier run.

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::budgets::Budgets;

/// What a measurement counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Unit {
    /// Milliseconds.
    Ms,
    /// Megabytes (MiB).
    Mb,
}

impl Unit {
    const fn label(self) -> &'static str {
        match self {
            Self::Ms => "ms",
            Self::Mb => "MB",
        }
    }
}

/// One measurement.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Metric {
    /// Its name, such as `search-keystroke-10k-p95-ms`.
    pub name: String,
    /// Its value, in `unit`.
    pub value: f64,
    /// What it counts.
    pub unit: Unit,
}

impl Metric {
    /// A time in milliseconds.
    pub fn ms(name: &str, value: f64) -> Self {
        Self {
            name: name.to_owned(),
            value,
            unit: Unit::Ms,
        }
    }

    /// An amount of memory in megabytes.
    pub fn mb(name: &str, value: f64) -> Self {
        Self {
            name: name.to_owned(),
            value,
            unit: Unit::Mb,
        }
    }
}

/// A run's results, as `--json` writes them and `--baseline` reads them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Report {
    /// Every measurement.
    pub metrics: Vec<Metric>,
    /// Every broken budget and regression, as sentences.
    #[serde(default)]
    pub failures: Vec<String>,
}

impl Report {
    /// Checks `metrics` against `budgets` and, when given, the `baseline` run.
    pub fn check(metrics: Vec<Metric>, budgets: &Budgets, baseline: Option<&Report>) -> Self {
        let mut failures = Vec::new();
        for metric in &metrics {
            if let Some(limit) = budgets.limit(&metric.name)
                && metric.value > limit
            {
                failures.push(format!(
                    "{} is {:.2} {}, over its budget of {limit} {}",
                    metric.name,
                    metric.value,
                    metric.unit.label(),
                    metric.unit.label()
                ));
            }
            let earlier = baseline
                .filter(|_| budgets.compares(&metric.name))
                .and_then(|baseline| baseline.metrics.iter().find(|m| m.name == metric.name));
            if let Some(earlier) = earlier {
                let allowed = budgets.allowed_after(earlier);
                if metric.value > allowed {
                    failures.push(format!(
                        "{} regressed from {:.2} to {:.2} {} (allowed up to {allowed:.2})",
                        metric.name,
                        earlier.value,
                        metric.value,
                        metric.unit.label()
                    ));
                }
            }
        }
        Self { metrics, failures }
    }

    /// A table of the measurements with their budgets and earlier values, then the failures.
    pub fn table(&self, budgets: &Budgets, baseline: Option<&Report>) -> String {
        let width = self
            .metrics
            .iter()
            .map(|metric| metric.name.len())
            .max()
            .unwrap_or(0);
        let mut out = String::new();
        let _ = writeln!(
            out,
            "{:width$}  {:>10}  {:>10}  {:>10}",
            "metric", "value", "budget", "baseline"
        );
        for metric in &self.metrics {
            let budget = budgets
                .limit(&metric.name)
                .map_or_else(|| "-".to_owned(), |limit| format!("{limit}"));
            let earlier = baseline
                .and_then(|baseline| baseline.metrics.iter().find(|m| m.name == metric.name))
                .map_or_else(|| "-".to_owned(), |earlier| format!("{:.2}", earlier.value));
            let _ = writeln!(
                out,
                "{:width$}  {:>7.2} {:2}  {budget:>10}  {earlier:>10}",
                metric.name,
                metric.value,
                metric.unit.label()
            );
        }
        if self.failures.is_empty() {
            out.push_str("\nAll budgets met.\n");
        } else {
            out.push('\n');
            for failure in &self.failures {
                let _ = writeln!(out, "FAIL {failure}");
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn budgets() -> Budgets {
        Budgets::parse(
            r#"
            [budgets]
            search-p95-ms = 16
            memory-mb = 150

            [regression]
            tolerance = 0.10
            slack-ms = 1.0
            slack-mb = 5.0
            compare = ["search-p95-ms", "memory-mb"]
            "#,
        )
        .expect("budgets")
    }

    #[test]
    fn fails_over_budget() {
        let report = Report::check(
            vec![
                Metric::ms("search-p95-ms", 17.5),
                Metric::mb("memory-mb", 90.0),
            ],
            &budgets(),
            None,
        );
        assert_eq!(
            report.failures,
            ["search-p95-ms is 17.50 ms, over its budget of 16 ms"]
        );
        assert!(
            report
                .table(&budgets(), None)
                .contains("FAIL search-p95-ms")
        );
    }

    #[test]
    fn fails_on_regressions_beyond_tolerance_and_slack() {
        let baseline = Report {
            metrics: vec![
                Metric::ms("search-p95-ms", 10.0),
                Metric::mb("memory-mb", 100.0),
            ],
            failures: Vec::new(),
        };
        // 10 % plus 1 ms on 10 ms: up to 12 ms.
        let within = Report::check(
            vec![
                Metric::ms("search-p95-ms", 11.9),
                Metric::mb("memory-mb", 114.0),
            ],
            &budgets(),
            Some(&baseline),
        );
        assert!(within.failures.is_empty(), "{:?}", within.failures);
        let beyond = Report::check(
            vec![
                Metric::ms("search-p95-ms", 12.5),
                Metric::mb("memory-mb", 116.0),
            ],
            &budgets(),
            Some(&baseline),
        );
        assert_eq!(beyond.failures.len(), 2, "{:?}", beyond.failures);
        assert!(beyond.failures[0].starts_with("search-p95-ms regressed from 10.00 to 12.50"));
    }

    #[test]
    fn round_trips_as_json() {
        let report = Report {
            metrics: vec![Metric::ms("a", 1.5)],
            failures: vec!["x".into()],
        };
        let json = serde_json::to_string(&report).expect("json");
        assert!(json.contains(r#""unit":"ms""#));
        assert_eq!(serde_json::from_str::<Report>(&json).expect("read"), report);
    }
}
