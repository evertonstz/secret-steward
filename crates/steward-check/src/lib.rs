//! Checking a command: what each checker is asked, which scripts it is shown, and what the answers come to.
//!
//! Nothing here reads a file, starts a program or uses the network: the helper reads the scripts, and `steward-checker`
//! asks one checker.

pub mod case;
pub mod claude;
pub mod decide;
pub mod files;
pub mod jev;
pub mod job;
pub mod layers;
