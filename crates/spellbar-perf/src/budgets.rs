//! The budgets file: a limit per metric, and how far a metric may move from an earlier run.
//!
//! ```toml
//! [budgets]
//! search-keystroke-10k-p95-ms = 16
//!
//! [regression]
//! tolerance = 0.10          # 10 % over the baseline…
//! slack-ms = 1.0            # …plus this much, so noise in tiny numbers does not fail
//! slack-mb = 5.0
//! compare = ["search-keystroke-10k-p95-ms"]
//! ```

use std::collections::BTreeMap;

use toml_edit::{DocumentMut, Item};

use crate::report::{Metric, Unit};

/// The parsed budgets file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Budgets {
    limits: BTreeMap<String, f64>,
    tolerance: f64,
    slack_ms: f64,
    slack_mb: f64,
    compare: Vec<String>,
}

fn number(item: &Item) -> Option<f64> {
    #[allow(clippy::cast_precision_loss, reason = "budgets are small numbers")]
    item.as_float()
        .or_else(|| item.as_integer().map(|value| value as f64))
}

impl Budgets {
    /// Reads a budgets file's text.
    ///
    /// # Errors
    ///
    /// When it is not TOML or a value is not a number.
    pub fn parse(text: &str) -> Result<Self, String> {
        let document: DocumentMut = text.parse().map_err(|error| format!("{error}"))?;
        let mut budgets = Self::default();
        if let Some(table) = document.get("budgets").and_then(Item::as_table_like) {
            for (name, value) in table.iter() {
                let limit =
                    number(value).ok_or_else(|| format!("budgets.{name} is not a number"))?;
                budgets.limits.insert(name.to_owned(), limit);
            }
        }
        if let Some(table) = document.get("regression").and_then(Item::as_table_like) {
            let field = |key: &str| -> Result<f64, String> {
                table.get(key).map_or(Ok(0.0), |value| {
                    number(value).ok_or_else(|| format!("regression.{key} is not a number"))
                })
            };
            budgets.tolerance = field("tolerance")?;
            budgets.slack_ms = field("slack-ms")?;
            budgets.slack_mb = field("slack-mb")?;
            if let Some(compare) = table.get("compare") {
                let names = compare
                    .as_array()
                    .ok_or("regression.compare is not a list")?;
                budgets.compare = names
                    .iter()
                    .map(|name| {
                        name.as_str()
                            .map(str::to_owned)
                            .ok_or_else(|| "regression.compare holds a non-string".to_owned())
                    })
                    .collect::<Result<_, _>>()?;
            }
        }
        Ok(budgets)
    }

    /// The budget of the metric `name`, if it has one.
    pub fn limit(&self, name: &str) -> Option<f64> {
        self.limits.get(name).copied()
    }

    /// Whether the metric `name` is compared with the baseline: stable enough that a change
    /// means a change in the code.
    pub fn compares(&self, name: &str) -> bool {
        self.compare.iter().any(|compared| compared == name)
    }

    /// The highest value allowed after the baseline's `earlier`.
    pub fn allowed_after(&self, earlier: &Metric) -> f64 {
        let slack = match earlier.unit {
            Unit::Ms => self.slack_ms,
            Unit::Mb => self.slack_mb,
        };
        earlier.value.mul_add(1.0 + self.tolerance, slack)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_shipped_budgets() {
        let budgets =
            Budgets::parse(include_str!("../budgets.toml")).expect("the shipped budgets parse");
        assert_eq!(budgets.limit("search-keystroke-10k-p95-ms"), Some(16.0));
        assert!(budgets.compares("search-keystroke-10k-p95-ms"));
        assert!(
            budgets
                .compare
                .iter()
                .all(|name| budgets.limits.contains_key(name)),
            "only budgeted metrics are compared"
        );
    }

    #[test]
    fn refuses_what_is_not_a_number() {
        assert!(Budgets::parse("[budgets]\nx = \"fast\"").is_err());
        assert!(Budgets::parse("[regression]\ncompare = [1]").is_err());
        assert_eq!(Budgets::parse("").expect("empty"), Budgets::default());
    }
}
