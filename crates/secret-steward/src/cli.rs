use std::{
    env, fs,
    io::{self, IsTerminal as _, Read as _, Write as _},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    sync::Arc,
};

use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use clap::{Parser, Subcommand};
use serde_json::{Value, json};
use steward_core::{Fail, Secret, model::Workspace, plain};
use steward_run::Output;

use crate::{
    agent, client,
    host::Host,
    setup, typing, update,
    wire::{self, Allowed, Body, Call, RunMessage},
};

/// Nothing ran: the code a shell uses for a command it could not execute.
const NOT_RUN: u8 = 126;

#[derive(Debug, Parser)]
#[command(
    name = "secret-steward",
    version,
    about = "Keeps secrets that Claude can use but not read"
)]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Debug, Subcommand)]
enum Cmd {
    /// Sign this program with your passphrase and install it with its plugin. Run it after every brew install or upgrade
    Setup(setup::Options),
    /// Remove the installed program and plugin. The stored secrets stay
    Uninstall,
    /// Show the installed version, whether it is signed, and whether an update waits for setup
    Status,
    /// One request from the plugin: JSON on stdin, JSON on stdout
    #[command(hide = true)]
    Call,
    /// Run a command with secrets and mask its output
    #[command(hide = true)]
    Run {
        #[arg(long)]
        ticket: String,
        #[arg(long, value_delimiter = ',')]
        names: Vec<String>,
        #[arg(long)]
        root: String,
        #[arg(long)]
        main: Option<String>,
        command: String,
    },
    /// Print the folder a command ended in, once
    #[command(hide = true)]
    Cwd { ticket: String },
    /// Ask for a value in this terminal
    #[command(hide = true)]
    Type { ticket: String },
    /// The background program
    #[command(hide = true)]
    Agent {
        #[arg(long)]
        detach: bool,
    },
}

#[allow(clippy::needless_pass_by_value)]
pub fn main(host: Arc<dyn Host>) -> ExitCode {
    let h = host.as_ref();
    match Cli::parse().command {
        Cmd::Setup(options) => report(setup::run(h, &options)),
        Cmd::Uninstall => report(setup::uninstall(h)),
        Cmd::Status => {
            print!("{}", status(h));
            ExitCode::SUCCESS
        }
        Cmd::Call => {
            println!("{}", call(h).unwrap_or_else(|f| wire::no(&f)));
            ExitCode::SUCCESS
        }
        Cmd::Run {
            ticket,
            names,
            root,
            main,
            command,
        } => match run(
            h,
            ticket,
            &names,
            Workspace {
                root,
                main_root: main,
            },
            command,
        ) {
            Ok(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
            Err(fail) => {
                eprintln!("secret-steward: {fail}");
                ExitCode::from(NOT_RUN)
            }
        },
        Cmd::Cwd { ticket } => {
            if let Some(folder) = folder_file(h, &ticket).and_then(|f| {
                fs::read_to_string(&f)
                    .ok()
                    .inspect(|_| drop(fs::remove_file(&f)))
            }) {
                print!("{}", folder.strip_suffix('\n').unwrap_or(&folder));
            }
            ExitCode::SUCCESS
        }
        Cmd::Type { ticket } => type_here(h, ticket),
        Cmd::Agent { detach: true } => detach(h),
        Cmd::Agent { detach: false } => report(agent::run(&host).map_err(Into::into)),
    }
}

fn report(result: anyhow::Result<()>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("secret-steward: {e:#}");
            ExitCode::FAILURE
        }
    }
}

/// For the person: about the installed program, also when Homebrew's copy is asked. That copy is never signed and
/// only runs `setup`.
fn status(host: &dyn Host) -> String {
    let Some(installed) = setup::ask(host.installed(), "status") else {
        return "Not installed yet. Run: secret-steward setup\n".into();
    };
    let version = installed["version"].as_str().unwrap_or("unknown");
    let signed = if installed["signed"] == true {
        "signed"
    } else {
        "not signed"
    };
    let update = update::ready(host, version).map_or_else(String::new, |v| {
        format!("Update ready: {v}. Run: secret-steward setup\n")
    });
    format!("Installed: {version}, {signed}\n{update}")
}

fn detach(host: &dyn Host) -> ExitCode {
    use std::os::unix::process::CommandExt as _;
    let started = host.program().and_then(|mut c| {
        c.arg("agent")
            .current_dir("/")
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
    });
    if started.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn call(host: &dyn Host) -> Result<Value, Fail> {
    let mut text = String::new();
    io::stdin()
        .read_to_string(&mut text)
        .map_err(|_| Fail::invalid("The request could not be read."))?;
    let call: Call = serde_json::from_str(&text)
        .map_err(|e| Fail::invalid(format!("The request is not valid: {e}.")))?;
    if matches!(call, Call::Status) {
        return Ok(agent::local_status(host));
    }
    let rex = TYPES_IN_REX && env::var_os("REX_BLOCK").is_some();
    let (answer, mut line) = client::ask(host, Body::Call { call, rex })?;
    let Some(ticket) = answer["terminal"].as_str() else {
        return Ok(answer);
    };
    let opened = open_rex(host, ticket);
    let lost = |_| Fail::internal("The helper's background program stopped without an answer.");
    wire::send(&mut line.out, &json!({ "opened": opened })).map_err(lost)?;
    wire::receive(&mut line.from).map_err(lost)
}

/// Off for now (D66): every value is typed in the helper's window. What the terminal needs stays here, in the agent and
/// in `typing`, for a setting that lets the person choose.
const TYPES_IN_REX: bool = false;

/// Opens a floating terminal in the Rex tab this command runs in (D40).
fn open_rex(host: &dyn Host, ticket: &str) -> bool {
    let Ok(program) = host.program() else {
        return false;
    };
    let quote = |s: &str| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""));
    let mut argv: Vec<String> = vec![program.get_program().to_string_lossy().into_owned()];
    argv.extend(program.get_args().map(|a| a.to_string_lossy().into_owned()));
    argv.extend(["type".to_owned(), ticket.to_owned()]);
    let command = argv.iter().map(|a| quote(a)).collect::<Vec<_>>().join(", ");
    let lua = format!(
        "local r, err = rex.session.new_layer{{ focus = true, bounds = {{0.25, 0.3, 0.5, 0.3}}, layout = rex.layout.block{{ flavor = \"com.superlogical.terminal.shell\", options = {{ command = {{ {command} }}, shell = \"none\" }} }} }}\nif not r then error(err and err.message or \"no layer\") end"
    );
    let Some(rex) = rex_program() else {
        return false;
    };
    Command::new(rex)
        .args(["do", "-e", &lua])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Where the Rex command line tool may be: fixed places, never a search of `PATH` or a `HOME` the caller set. A look-alike
/// `rex` would show its own terminal and keep what the person types.
fn rex_program() -> Option<PathBuf> {
    first_program(&rex_places(login_home().as_deref()))
}

fn rex_places(home: Option<&Path>) -> Vec<PathBuf> {
    let mut places: Vec<PathBuf> = home
        .map(|h| {
            h.join("Library/Application Support/com.superlogical.rex/RexServer/Versions/Current/Rex Server.app/Contents/MacOS/rex")
        })
        .into_iter()
        .collect();
    places.extend(["/opt/homebrew/bin/rex", "/usr/local/bin/rex"].map(PathBuf::from));
    places
}

fn first_program(places: &[PathBuf]) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt as _;
    places
        .iter()
        .find(|p| {
            p.is_absolute()
                && fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
        .cloned()
}

/// The home folder the system's user database names for this user. `HOME` is the caller's to set.
fn login_home() -> Option<PathBuf> {
    let out = Command::new("/usr/bin/id")
        .arg("-P")
        .stdin(Stdio::null())
        .output()
        .ok()?;
    let line = String::from_utf8(out.stdout).ok()?;
    let home = line.trim_end().split(':').nth(8)?;
    home.starts_with('/').then(|| PathBuf::from(home))
}

fn type_here(host: &dyn Host, ticket: String) -> ExitCode {
    let Ok((info, mut line)) = client::ask(host, Body::Typing(ticket)) else {
        return ExitCode::FAILURE;
    };
    if info["ok"] != true || !io::stdin().is_terminal() {
        return ExitCode::FAILURE;
    }
    let show = |k: &str| steward_core::request::visible(info[k].as_str().unwrap_or_default());
    println!(
        "\n  \x1b[1;36m{}\x1b[0m\n  \x1b[2m{}\x1b[0m\n\n  Paste works. \x1b[32mEnter\x1b[0m stores it, \x1b[31mCtrl-C\x1b[0m cancels.\n",
        show("title"),
        show("subtitle")
    );
    let value = typing::read("  Value: ", 1).map_or_else(
        |_| Secret::new(Vec::new()),
        |mut v| Secret::new(std::mem::take(&mut *v).into_bytes()),
    );
    let sent = wire::send(
        &mut line.out,
        &zeroize::Zeroizing::new(B64.encode(value.expose())),
    )
    .is_ok();
    let stored = sent && wire::receive::<Value>(&mut line.from).is_ok_and(|v| v["ok"] == true);
    if stored {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn folder_file(host: &dyn Host, ticket: &str) -> Option<PathBuf> {
    let is_ticket = ticket.len() == 32 && ticket.chars().all(|c| c.is_ascii_hexdigit());
    is_ticket.then(|| host.data_dir().join("cwd").join(ticket))
}

fn run(
    host: &dyn Host,
    ticket: String,
    names: &[String],
    workspace: Workspace,
    command: String,
) -> Result<i32, Fail> {
    let folder = env::current_dir().map_err(|_| Fail::invalid("The current folder is gone."))?;
    let end =
        folder_file(host, &ticket).ok_or_else(|| Fail::invalid("The ticket is not valid."))?;
    let shell = steward_run::shell(env::var("SHELL").ok().as_deref());
    let message = RunMessage {
        ticket,
        names: names.to_vec(),
        command,
        workspace,
        folder: folder.to_string_lossy().into_owned(),
        shell: shell.clone(),
        path: env::var("PATH").unwrap_or_default(),
    };
    let (answer, mut line) = client::ask(host, Body::Run(message))?;
    if answer["ok"] != true {
        return Err(serde_json::from_value(answer)
            .unwrap_or_else(|_| Fail::internal("The helper's answer could not be read.")));
    }
    let allowed: Allowed = wire::receive(&mut line.from).map_err(|_| {
        Fail::internal("The helper's background program stopped without an answer.")
    })?;
    drop(line);
    let values = allowed
        .values
        .into_iter()
        .map(|(n, v)| {
            B64.decode(v.as_bytes())
                .map(|v| (n, Arc::new(Secret::new(v))))
                .map_err(|_| Fail::internal("The helper's answer could not be read."))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let out = Output {
        stdout: Box::new(io::stdout()),
        stderr: Box::new(io::stderr()),
    };
    let done = if let Some(program) = allowed.program {
        let call = plain::parse(&allowed.command, names)
            .map_err(|why| Fail::internal(format!("The command {why}.")))?;
        steward_run::plain(&plain::PlainCall { program, ..call }, &values, out)
    } else {
        if let Some(dir) = end.parent() {
            agent::private_dir(dir).map_err(|e| {
                Fail::internal(format!("The helper's folder could not be made: {e}."))
            })?;
        }
        steward_run::in_shell(&shell, &allowed.command, &values, Some(&end), out)
    };
    let _ = io::stdout().flush();
    done.map_err(|e| Fail::internal(format!("{e}.")))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn rex_is_looked_for_in_fixed_places_only() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let at = rex_places(Some(home));
        assert!(at[0].starts_with(home) && at[0].ends_with("MacOS/rex"));
        assert!(at.iter().all(|p| p.is_absolute()));
        assert_eq!(first_program(&at), None, "nothing there");
        // A file that is not executable, and a folder, are not programs.
        fs::create_dir_all(at[0].parent().unwrap()).unwrap();
        fs::write(&at[0], "").unwrap();
        assert_eq!(first_program(&at), None);
        fs::set_permissions(&at[0], std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        assert_eq!(first_program(&at), Some(at[0].clone()));
        // A bare name is never searched for.
        assert_eq!(first_program(&[PathBuf::from("sh")]), None);
    }

    // `id -P` is macOS's.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_home_comes_from_the_user_database() {
        let home = login_home().unwrap();
        assert!(home.is_absolute());
        assert!(home.is_dir());
    }
}
