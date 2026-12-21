//! One program with an empty environment, a deadline and a limit on what it may answer.

use std::{
    io::{Read, Write as _},
    os::unix::process::CommandExt as _,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

const OUT_MAX: u64 = 1_000_000;

#[derive(Debug)]
pub struct Started {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: Option<ChildStdout>,
    deadline: Instant,
}

/// Nothing of the caller's environment gets through: a variable can load code or send an answer elsewhere. A program of
/// the system starts in `/`, any other in the empty folder this one was started in.
pub fn start(
    program: &str,
    args: &[&str],
    env: &[(&str, &str)],
    time: Duration,
) -> Result<Started, String> {
    let mut command = Command::new(program);
    if program.starts_with("/usr/bin/") {
        command.current_dir("/");
    }
    let mut child = command
        .args(args)
        .env_clear()
        .envs(env.iter().copied())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|e| format!("{program} did not start: {e}"))?;
    Ok(Started {
        stdin: child.stdin.take(),
        stdout: child.stdout.take(),
        child,
        deadline: Instant::now() + time,
    })
}

impl Started {
    pub fn id(&self) -> u32 {
        self.child.id()
    }

    /// Sends `input`, closes it and waits for the end of the output. The program has to end well.
    pub fn finish(self, input: Vec<u8>) -> Result<String, String> {
        match self.end(input)? {
            (out, true) => Ok(out),
            _ => Err("it failed".to_owned()),
        }
    }

    /// The same for a program that says on its output why it failed. True: it ended well.
    pub fn end(mut self, input: Vec<u8>) -> Result<(String, bool), String> {
        let (Some(mut to), Some(from)) = (self.stdin.take(), self.stdout.take()) else {
            return Err("no pipe".to_owned());
        };
        // In threads of their own: a program that reads nothing, or a child of it that keeps the pipe, must not hold this.
        thread::spawn(move || to.write_all(&input));
        let (send, read) = mpsc::channel();
        thread::spawn(move || {
            let mut out = Vec::new();
            let done = from.take(OUT_MAX + 1).read_to_end(&mut out);
            let _ = send.send(done.map(|_| out));
        });
        let out = read
            .recv_timeout(self.deadline.saturating_duration_since(Instant::now()))
            .map_err(|_| "it took too long".to_owned())?
            .map_err(|e| e.to_string())?;
        if out.len() as u64 > OUT_MAX {
            return Err("its answer is too long".to_owned());
        }
        let is_well = loop {
            match self.child.try_wait() {
                Ok(Some(status)) => break status.success(),
                Ok(None) if Instant::now() < self.deadline => {
                    thread::sleep(Duration::from_millis(5));
                }
                _ => return Err("it took too long".to_owned()),
            }
        };
        let out = String::from_utf8(out).map_err(|_| "its answer is not text".to_owned())?;
        Ok((out, is_well))
    }
}

impl Drop for Started {
    fn drop(&mut self) {
        // With all that it started. A group that is gone already is fine.
        if matches!(self.child.try_wait(), Ok(None)) {
            let group = format!("-{}", self.child.id());
            let _ = Command::new("/bin/kill")
                .args(["-9", "--", &group])
                .output();
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
