//! The rules of secret-steward, with no files, network, clock or screen (see `architecture.toml`).
//!
//! The core writes the request, checks the answer, and decides what opens and what runs. Everything else plugs in
//! through [`plug`]: how the person is asked, how bytes travel, and what opens a secret.

pub mod approval;
pub mod asks;
pub mod check;
pub mod fail;
pub mod log;
pub mod mask;
pub mod model;
pub mod open;
pub mod plain;
pub mod plug;
pub mod policy;
pub mod question;
pub mod remote;
pub mod request;
pub mod seal;
pub mod secret;
pub mod service;
pub mod sheet;

pub use fail::{Code, Fail};
pub use secret::Secret;
