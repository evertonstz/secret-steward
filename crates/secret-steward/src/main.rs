use std::process::ExitCode;

#[cfg(target_os = "macos")]
fn main() -> ExitCode {
    secret_steward::cli::main(std::sync::Arc::new(secret_steward::mac::MacHost))
}

#[cfg(not(target_os = "macos"))]
#[allow(clippy::print_stderr)]
fn main() -> ExitCode {
    eprintln!("secret-steward: only macOS is supported");
    ExitCode::FAILURE
}
