//! Built-in providers.

mod applications;
mod calculator;
mod commands;

pub use applications::ApplicationsProvider;
pub use calculator::CalculatorProvider;
pub use commands::{Command, CommandHandler, CommandsProvider, RUN_ACTION};
