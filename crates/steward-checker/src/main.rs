//! Asks one checker about one command, or finds the scripts a command runs: a request as JSON on standard input, its reply
//! on standard output.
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

use steward_check::job::Request;
use steward_checker::plan::plan_with;

const JOB_MAX: u64 = 2_000_000;

fn main() -> ExitCode {
    let mut text = String::new();
    let request = std::io::stdin()
        .take(JOB_MAX)
        .read_to_string(&mut text)
        .ok()
        .and_then(|_| serde_json::from_str::<Request>(&text).ok());
    let Some(request) = request else {
        return ExitCode::FAILURE;
    };
    let reply = match request {
        Request::Ask(job) => serde_json::to_vec(&ask::ask(&job)),
        Request::Plan(of) => {
            serde_json::to_vec(&plan_with(&of.command, &of.folder, &of.home, &of.recipes))
        }
    };
    let sent = reply.is_ok_and(|bytes| std::io::stdout().write_all(&bytes).is_ok());
    if sent {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
