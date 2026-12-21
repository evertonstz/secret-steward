//! Runs an approved command and masks its output.
//!
//! A value reaches the shell through a pipe and becomes a variable that is not exported: it is in no argument list and
//! in no environment unless the command puts it there.

use std::{
    ffi::OsString,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::{Arc, mpsc},
    thread,
    time::Duration,
};

use steward_core::{
    Secret,
    mask::Masker,
    plain::{Part, PlainCall, Word},
};

/// After the command ended, how long a program it left behind may still write to our output.
const LEFTOVER: Duration = Duration::from_millis(500);
/// Variables that make a shell or the loader run something else, or a `cd` go somewhere else, than the command says.
const DROPPED: [&str; 13] = [
    "PS4",
    "NULLCMD",
    "READNULLCMD",
    "CDPATH",
    "FPATH",
    "SHELLOPTS",
    "BASHOPTS",
    "BASH_ENV",
    "ENV",
    "ZDOTDIR",
    "DYLD_INSERT_LIBRARIES",
    "DYLD_LIBRARY_PATH",
    "DYLD_FRAMEWORK_PATH",
];

type Values = [(String, Arc<Secret>)];

#[derive(Debug, thiserror::Error)]
pub enum RunError {
    #[error("the command could not start: {0}")]
    Start(io::Error),
    #[error("a secret's name is not valid")]
    Name,
    #[error("a path holds a NUL")]
    Nul,
}

/// The shells that may run a command. Fixed system paths: a name or a folder taken from the environment could lead to
/// a program that reads every value in the clear.
const SHELLS: [&str; 3] = ["/bin/zsh", "/bin/bash", "/bin/sh"];

/// The user's shell when it is exactly one of `SHELLS`, else zsh (bash where zsh is missing).
pub fn shell(wanted: Option<&str>) -> String {
    let known = wanted.filter(|s| SHELLS.contains(s) && Path::new(s).exists());
    known
        .unwrap_or(if Path::new("/bin/zsh").exists() {
            "/bin/zsh"
        } else {
            "/bin/bash"
        })
        .to_owned()
}

/// Finds a program the way a shell does, as an absolute path.
pub fn resolve(program: &str, path: &str, cwd: &Path) -> Option<String> {
    let is_program = |p: &Path| {
        use std::os::unix::fs::PermissionsExt as _;
        p.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    let found = if program.contains('/') {
        Some(PathBuf::from(program)).filter(|p| p.is_absolute() && is_program(p))
    } else {
        path.split(':')
            .map(|d| cwd.join(d).join(program))
            .find(|p| is_program(p))
    };
    found.and_then(|p| p.to_str().map(str::to_owned))
}

/// A program of the person with nothing of the caller's environment. `home`: the person's home folder.
pub fn bare(program: &Path, home: &Path) -> Command {
    let mut command = Command::new(program);
    command
        .env_clear()
        .env("HOME", home)
        .env("PATH", "/usr/bin:/bin");
    if let Some(user) = home.file_name() {
        command.env("USER", user);
    }
    command
}

/// One word for a shell, whatever is in it. No shell can be given a NUL.
pub fn quote(text: &str) -> Result<String, RunError> {
    let word = shlex::try_quote(text).map_err(|_| RunError::Nul)?;
    Ok(word.into_owned())
}

fn is_identifier(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Runs `command` in a shell. `home`: the person's home folder, whatever the caller says it is. `end_folder`: a file that receives the folder the command ended in.
pub fn in_shell(
    shell: &str,
    command: &str,
    values: &Values,
    home: &Path,
    end_folder: Option<&Path>,
    out: Output,
) -> Result<i32, RunError> {
    if !values.iter().all(|(n, _)| is_identifier(n)) {
        return Err(RunError::Name);
    }
    // On the first line, so the line numbers in the shell's errors are the command's own.
    let mut script = String::from("exec 3<&0 </dev/null; ");
    for (name, _) in values {
        script.push_str(&format!(
            "IFS= read -r -d '' {name} <&3; typeset +x {name}; "
        ));
    }
    script.push_str("exec 3<&-; ");
    if let Some(file) = end_folder.and_then(Path::to_str) {
        script.push_str(&format!(
            "trap {} EXIT; ",
            quote(&format!("pwd -P >| {}", quote(file)?))?
        ));
    }
    script.push_str(command);
    let mut cmd = Command::new(shell);
    if shell == "/bin/zsh" {
        cmd.args(["-f", "-c"]);
    } else {
        cmd.args(["--noprofile", "--norc", "-c"]);
    }
    cmd.arg(script).stdin(Stdio::piped());
    let mut child = start(&mut cmd, home)?;
    if let Some(mut pipe) = child.stdin.take() {
        // A shell that ended early closes the pipe; its exit code tells the rest.
        for (_, value) in values {
            let _ = pipe
                .write_all(value.expose())
                .and_then(|()| pipe.write_all(&[0]));
        }
    }
    finish(child, values, out)
}

/// Runs a plain call with no shell.
pub fn plain(call: &PlainCall, values: &Values, home: &Path, out: Output) -> Result<i32, RunError> {
    let fill = |word: &Word| -> Result<OsString, RunError> {
        let mut bytes = Vec::new();
        for part in word {
            match part {
                Part::Text(t) => bytes.extend(t.as_bytes()),
                Part::Secret(name) => bytes.extend(
                    values
                        .iter()
                        .find(|(n, _)| n == name)
                        .ok_or(RunError::Name)?
                        .1
                        .expose(),
                ),
            }
        }
        Ok(std::os::unix::ffi::OsStringExt::from_vec(bytes))
    };
    let mut cmd = Command::new(&call.program);
    for word in &call.args {
        cmd.arg(fill(word)?);
    }
    cmd.stdin(Stdio::null());
    for (name, word) in &call.env {
        cmd.env(name, fill(word)?);
    }
    finish(start(&mut cmd, home)?, values, out)
}

fn start(cmd: &mut Command, home: &Path) -> Result<Child, RunError> {
    for d in DROPPED {
        cmd.env_remove(d);
    }
    // bash takes a function from the environment, also one with the name of a program.
    for (name, _) in std::env::vars_os() {
        if name.as_encoded_bytes().starts_with(b"BASH_FUNC_") {
            cmd.env_remove(name);
        }
    }
    // The checks read `~/x.sh` in the person's own home folder, so that is where the shell has to look.
    cmd.env("HOME", home);
    cmd.stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(RunError::Start)
}

/// Where masked output goes.
pub struct Output {
    pub stdout: Box<dyn Write + Send>,
    pub stderr: Box<dyn Write + Send>,
}

impl std::fmt::Debug for Output {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Output")
    }
}

fn copy(
    mut from: impl Read + Send + 'static,
    mut to: Box<dyn Write + Send>,
    mut masker: Masker,
    done: mpsc::Sender<()>,
) {
    thread::spawn(move || {
        let mut buffer = [0; 16 * 1024];
        loop {
            match from.read(&mut buffer) {
                Ok(0) => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => break,
                Ok(n) => {
                    if to
                        .write_all(&masker.push(&buffer[..n]))
                        .and_then(|()| to.flush())
                        .is_err()
                    {
                        break;
                    }
                }
            }
        }
        let _ = to.write_all(&masker.finish()).and_then(|()| to.flush());
        let _ = done.send(());
    });
}

fn finish(mut child: Child, values: &Values, out: Output) -> Result<i32, RunError> {
    let masker = || Masker::new(values.iter().map(|(n, v)| (n.as_str(), v.as_ref())));
    let (tx, rx) = mpsc::channel();
    if let Some(pipe) = child.stdout.take() {
        copy(pipe, out.stdout, masker(), tx.clone());
    }
    if let Some(pipe) = child.stderr.take() {
        copy(pipe, out.stderr, masker(), tx);
    }
    let status = child.wait().map_err(RunError::Start)?;
    for _ in 0..2 {
        // A program left in the background keeps the pipe open; the command itself is over.
        if rx.recv_timeout(LEFTOVER).is_err() {
            break;
        }
    }
    Ok(code(status))
}

fn code(status: ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt as _;
    status
        .code()
        .unwrap_or_else(|| 128 + status.signal().unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    const VALUE: &str = "fake \"va'lue\" $HOME `x` \\ 123";
    const NAME: &str = "KEY_a1b2c3";

    #[derive(Clone, Default)]
    struct Kept(Arc<Mutex<Vec<u8>>>);
    impl Write for Kept {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_bare_program_gets_nothing_of_the_caller() {
        let out = bare(Path::new("/usr/bin/env"), Path::new("/Users/me"))
            .output()
            .unwrap();
        let out = String::from_utf8(out.stdout).unwrap();
        let mut lines: Vec<&str> = out.lines().collect();
        lines.sort_unstable();
        assert_eq!(lines, ["HOME=/Users/me", "PATH=/usr/bin:/bin", "USER=me"]);
    }

    /// Every character, first and in the middle: zsh gives some a meaning only at the start of a word.
    #[test]
    fn each_shell_reads_a_quoted_word_back() {
        let words: Vec<String> = (1..=127_u8)
            .map(char::from)
            .flat_map(|c| [format!("{c}a"), format!("a{c}b'\"{c}"), format!("é{c}")])
            .chain([String::new(), VALUE.into(), "=ls".into(), "~root".into()])
            .collect();
        let quoted: Vec<String> = words.iter().map(|w| quote(w).unwrap()).collect();
        let script = format!("printf '%s\\0' {}", quoted.join(" "));
        for shell in SHELLS {
            let out = Command::new(shell).args(["-c", &script]).output().unwrap();
            let read = String::from_utf8(out.stdout).unwrap();
            let read: Vec<&str> = read.split_terminator('\0').collect();
            assert_eq!(read, words, "{shell}");
        }
        assert!(quote("a\0b").is_err());
    }

    fn values() -> Vec<(String, Arc<Secret>)> {
        vec![
            (NAME.into(), Arc::new(Secret::new(VALUE.into()))),
            (
                "TWO_x1y2z3".into(),
                Arc::new(Secret::new(b"second\nvalue".to_vec())),
            ),
        ]
    }

    fn run(work: impl Fn(Output) -> Result<i32, RunError>) -> (i32, String, String) {
        let (out, err) = (Kept::default(), Kept::default());
        let code = work(Output {
            stdout: Box::new(out.clone()),
            stderr: Box::new(err.clone()),
        })
        .unwrap();
        let text = |k: Kept| String::from_utf8(k.0.lock().unwrap().clone()).unwrap();
        (code, text(out), text(err))
    }

    fn shells() -> Vec<String> {
        SHELLS
            .into_iter()
            // Only macOS's /bin/sh is bash; Linux's (dash) has no `read -d`, and the helper ships for macOS alone.
            .filter(|s| cfg!(target_os = "macos") || *s != "/bin/sh")
            .filter(|s| Path::new(s).exists())
            .map(Into::into)
            .collect()
    }

    fn sh(shell: &str, command: &str) -> (i32, String, String) {
        run(|out| in_shell(shell, command, &values(), Path::new("/"), None, out))
    }

    #[test]
    fn the_value_arrives_whole_and_leaves_masked() {
        for shell in shells() {
            let (code, out, err) = sh(
                &shell,
                "printf %s \"$KEY_a1b2c3\" | wc -c | tr -d ' '; echo \"$KEY_a1b2c3\"; echo \"$TWO_x1y2z3\" >&2; exit 3",
            );
            assert_eq!(code, 3);
            assert_eq!(
                out,
                format!("{}\n[secret:KEY_a1b2c3]\n", VALUE.len()),
                "{shell}"
            );
            assert_eq!(err, "[secret:TWO_x1y2z3]\n");
        }
    }

    #[test]
    fn a_started_program_does_not_inherit_it() {
        for shell in shells() {
            let (_, out, _) = sh(
                &shell,
                "set -a; env | grep -c KEY_a1b2c3; X=\"$KEY_a1b2c3\" env | grep -c '^X='; ps -o args= -p $$ | grep -c 'va[^.]lue'; :",
            );
            assert_eq!(out, "0\n1\n0\n", "{shell}");
        }
    }

    #[test]
    fn the_command_sees_an_ordinary_shell() {
        for shell in shells() {
            let (code, out, err) = sh(
                &shell,
                "cat; echo \"$# [$1]\"; cat <<'EOF'\nit's $X\nEOF\nnosuchprogram",
            );
            assert_eq!((code, out.as_str()), (127, "0 []\nit's $X\n"), "{shell}");
            assert!(err.contains("nosuchprogram"));
        }
    }

    /// The checks read the scripts of the person's own home folder.
    #[test]
    fn home_is_the_folder_it_is_given_and_not_the_callers() {
        for shell in shells() {
            let (_, out, _) = run(|o| {
                in_shell(
                    &shell,
                    "echo ~ $HOME",
                    &values(),
                    Path::new("/made/up"),
                    None,
                    o,
                )
            });
            assert_eq!(out, "/made/up /made/up\n", "{shell}");
        }
    }

    #[test]
    fn the_last_folder_is_kept_also_after_exit() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("it's here");
        for shell in shells() {
            for command in ["cd /usr/bin", "cd /usr/bin; exit 4", "cd /usr/bin; false"] {
                let _ = std::fs::remove_file(&file);
                let (code, _, _) = run(|out| {
                    in_shell(&shell, command, &values(), Path::new("/"), Some(&file), out)
                });
                assert_eq!(
                    std::fs::read_to_string(&file).unwrap(),
                    "/usr/bin\n",
                    "{shell} {command}"
                );
                assert_eq!(
                    code,
                    if command.ends_with('4') {
                        4
                    } else {
                        i32::from(command.ends_with("false"))
                    }
                );
            }
        }
    }

    #[test]
    fn only_a_fixed_system_shell_is_accepted() {
        for bad in [
            "/tmp/x/zsh",
            "/usr/local/bin/bash",
            "zsh",
            "/bin/zsh/",
            "/bin/../bin/zsh",
            "/bin/fish",
            "",
        ] {
            assert_eq!(shell(Some(bad)), shell(None), "{bad}");
        }
        for good in ["/bin/zsh", "/bin/bash", "/bin/sh"] {
            if Path::new(good).exists() {
                assert_eq!(shell(Some(good)), good);
            }
        }
    }

    #[test]
    fn a_background_program_does_not_hold_the_command() {
        let start = std::time::Instant::now();
        let (code, out, _) = sh(&shell(None), "sleep 20 & echo done");
        assert_eq!((code, out.as_str()), (0, "done\n"));
        assert!(start.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_plain_call_runs_without_a_shell() {
        let call = steward_core::plain::parse("LABEL=\"k=$KEY_a1b2c3\" sh -c 'echo \"$LABEL\" \"$0\" \"$#\"; exit 5' \"$KEY_a1b2c3\" '*'", &[NAME.into()]).unwrap();
        let call = PlainCall {
            program: "/bin/sh".into(),
            ..call
        };
        let (code, out, _) = run(|o| plain(&call, &values(), Path::new("/"), o));
        assert_eq!(
            (code, out.as_str()),
            (5, "k=[secret:KEY_a1b2c3] [secret:KEY_a1b2c3] 1\n")
        );
    }

    #[test]
    fn programs_are_found_like_a_shell_does() {
        let root = Path::new("/");
        assert_eq!(
            resolve("sh", "/nowhere:/bin", root).as_deref(),
            Some("/bin/sh")
        );
        assert_eq!(resolve("/bin/sh", "", root).as_deref(), Some("/bin/sh"));
        assert_eq!(resolve("bin/sh", "/bin", root), None);
        assert_eq!(resolve("nosuch", "/bin", root), None);
        assert_eq!(resolve("bin", "/", root), None, "a folder is not a program");
    }

    #[test]
    fn a_name_cannot_carry_shell_text() {
        let bad = vec![("X; rm".to_owned(), Arc::new(Secret::new(b"v".to_vec())))];
        assert!(
            in_shell(
                "/bin/sh",
                "",
                &bad,
                Path::new("/"),
                None,
                Output {
                    stdout: Box::new(io::sink()),
                    stderr: Box::new(io::sink())
                }
            )
            .is_err()
        );
    }
}
