//! The program: command line, background agent and setup. The only place where the parts are connected.
#![allow(clippy::print_stdout, clippy::print_stderr)]
// Signing and the Keychain exist only on macOS; elsewhere the crate is built for its checks alone.
#![cfg_attr(not(target_os = "macos"), allow(dead_code, unused_imports))]

pub mod agent;
pub mod cli;
pub mod client;
pub mod host;
pub mod looking;
#[cfg(target_os = "macos")]
pub mod mac;
pub mod macho;
pub mod page;
pub mod setup;
pub mod signing;
pub mod typing;
pub mod update;
pub mod wire;
pub mod workspace;
