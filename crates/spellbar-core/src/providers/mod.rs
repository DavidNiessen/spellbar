//! Built-in providers.

pub mod applications;
mod calculator;
mod commands;

pub use applications::{AppLaunch, ApplicationsProvider};
pub use calculator::CalculatorProvider;
pub use commands::{Command, CommandHandler, CommandsProvider, RUN_ACTION};
