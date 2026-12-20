//! Asks one checker about one command: a job as JSON on standard input, its reply on standard output.
//!
//! A program of its own, because it reads text that others wrote, uses the network and starts other programs. It is not
//! signed like the helper, so neither the Keychain nor the helper's socket answers it. It never decides.
#![allow(clippy::print_stdout)]

mod ask;
mod child;

use std::{
    io::{Read as _, Write as _},
    process::ExitCode,
};

use steward_check::job::{Job, Reply};

const JOB_MAX: u64 = 2_000_000;

fn main() -> ExitCode {
    let mut text = String::new();
    let job = std::io::stdin()
        .take(JOB_MAX)
        .read_to_string(&mut text)
        .ok()
        .and_then(|_| serde_json::from_str::<Job>(&text).ok());
    let Some(job) = job else {
        return ExitCode::FAILURE;
    };
    let reply: Reply = ask::ask(&job);
    let sent =
        serde_json::to_vec(&reply).is_ok_and(|bytes| std::io::stdout().write_all(&bytes).is_ok());
    if sent {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
