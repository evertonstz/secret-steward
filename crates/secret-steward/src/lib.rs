//! The program: command line, background agent and setup. The only place where the parts are connected.
#![allow(clippy::print_stdout, clippy::print_stderr)]

pub mod agent;
pub mod cli;
pub mod client;
pub mod host;
#[cfg(target_os = "macos")]
pub mod mac;
pub mod setup;
pub mod signing;
pub mod wire;
pub mod workspace;
