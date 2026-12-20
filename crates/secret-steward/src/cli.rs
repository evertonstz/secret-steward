use std::{
    env, fs,
    io::{self, Read as _, Write as _},
    path::PathBuf,
    process::{ExitCode, Stdio},
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use clap::{Parser, Subcommand};
use serde_json::Value;
use steward_core::{
    Fail, Secret, log::LogEntry, model::Workspace, plain, request::visible, service::is_ticket,
};
use steward_run::Output;

use crate::{
    agent, client,
    host::Host,
    setup, update,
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
    /// Without one, a window opens with your secrets
    #[command(subcommand)]
    command: Option<Cmd>,
}

#[derive(Debug, Subcommand)]
enum Cmd {
    /// Sign this program with your passphrase and install it with its plugin. Run it after every brew install or upgrade
    Setup(setup::Options),
    /// Remove the installed program and plugin. The stored secrets stay
    Uninstall,
    /// Show the installed version, whether it is signed, and whether an update waits for setup
    Status,
    /// The last commands that used a secret. Asks for your touch, and only in a terminal outside Claude Code
    Log {
        /// How many
        #[arg(default_value_t = 20)]
        count: usize,
    },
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
    /// The background program
    #[command(hide = true)]
    Agent {
        #[arg(long)]
        detach: bool,
    },
}

/// The command line as it is, for the test that looks for each command in the guide.
pub fn commands() -> clap::Command {
    use clap::CommandFactory as _;
    Cli::command()
}

#[allow(clippy::needless_pass_by_value)]
pub fn main(host: Arc<dyn Host>) -> ExitCode {
    let h = host.as_ref();
    let Some(command) = Cli::parse().command else {
        return told(asked(h, Call::Window).map(|_| {
            println!("Your secrets are open in a window.");
        }));
    };
    match command {
        Cmd::Setup(options) => report(setup::run(h, &options)),
        Cmd::Uninstall => report(setup::uninstall(h)),
        Cmd::Status => {
            print!("{}", status(h));
            ExitCode::SUCCESS
        }
        Cmd::Log { count } => told(asked(h, Call::Log).map(|a| {
            print!("{}", log_text(&a, count));
        })),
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
        Cmd::Agent { detach: true } => detach(h),
        Cmd::Agent { detach: false } => report(agent::run(&host).map_err(Into::into)),
    }
}

/// The answer to a command the person typed. A no is a failure of that command.
fn asked(host: &dyn Host, call: Call) -> Result<Value, Fail> {
    let (answer, _) = client::ask(host, Body::Call(call))?;
    if answer["ok"] == true {
        return Ok(answer);
    }
    Err(serde_json::from_value(answer)
        .unwrap_or_else(|_| Fail::internal("The helper's answer could not be read.")))
}

fn told(done: Result<(), Fail>) -> ExitCode {
    report(done.map_err(|f| anyhow::anyhow!("{f}")))
}

fn ago(seconds: u64) -> String {
    match seconds {
        0..60 => "just now".to_owned(),
        60..3600 => format!("{} min ago", seconds / 60),
        3600..86_400 => format!("{} h ago", seconds / 3600),
        _ => format!("{} days ago", seconds / 86_400),
    }
}

/// The newest last, as a terminal reads. A command is others' text: nothing in it may steer the terminal.
fn log_text(answer: &Value, count: usize) -> String {
    let entries: Vec<LogEntry> = serde_json::from_value(answer["log"].clone()).unwrap_or_default();
    if entries.is_empty() {
        return "No command has used a secret yet.\n".to_owned();
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let from = entries.len().saturating_sub(count);
    let mut out = String::new();
    for e in &entries[from..] {
        out.push_str(&format!(
            "{}, {}: {}\n  {} in {}\n",
            ago(now.saturating_sub(e.at)),
            e.outcome.words(),
            e.names.join(", "),
            visible(&e.asked_by),
            visible(&e.folder),
        ));
        for why in &e.why {
            out.push_str(&format!("  {}\n", visible(why)));
        }
        for line in visible(&e.command).lines() {
            out.push_str(&format!("    {line}\n"));
        }
        out.push('\n');
    }
    out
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
    Ok(client::ask(host, Body::Call(call))?.0)
}

fn folder_file(host: &dyn Host, ticket: &str) -> Option<PathBuf> {
    is_ticket(ticket).then(|| host.data_dir().join("cwd").join(ticket))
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
    let allowed: Allowed = line.receive().map_err(client::stopped)?;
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
        steward_run::plain(
            &plain::PlainCall { program, ..call },
            &values,
            &host.home(),
            out,
        )
    } else {
        if let Some(dir) = end.parent() {
            agent::private_dir(dir).map_err(|e| {
                Fail::internal(format!("The helper's folder could not be made: {e}."))
            })?;
        }
        steward_run::in_shell(
            &shell,
            &allowed.command,
            &values,
            &host.home(),
            Some(&end),
            out,
        )
    };
    let _ = io::stdout().flush();
    done.map_err(|e| Fail::internal(format!("{e}.")))
}
