//! The side that asks the agent. It starts the agent when none is running.

use std::{
    io::BufReader,
    os::unix::net::UnixStream,
    process::Stdio,
    thread,
    time::{Duration, Instant},
};

use serde_json::Value;
use steward_core::{Code, Fail};

use crate::{
    agent::{VERSION, socket_path},
    host::Host,
    wire::{self, Body, Message},
};

const START: Duration = Duration::from_secs(5);

#[derive(Debug)]
pub struct Line {
    pub from: BufReader<UnixStream>,
    pub out: UnixStream,
}

fn unavailable(why: &str) -> Fail {
    Fail::new(
        Code::Unavailable,
        format!("The helper's background program is not available: {why}."),
    )
}

/// Never sends anything to a program that is not this one.
fn connect(host: &dyn Host) -> Option<Result<UnixStream, Fail>> {
    let stream = UnixStream::connect(socket_path(&host.data_dir())).ok()?;
    Some(if host.peer(&stream).is_some() {
        Ok(stream)
    } else {
        Err(unavailable(
            "another program, or an older one, answers in its place",
        ))
    })
}

fn start(host: &dyn Host) -> Result<(), Fail> {
    let failed = |e: std::io::Error| unavailable(&e.to_string());
    // `agent --detach` starts the agent and ends, so the agent is nobody's child and outlives this command.
    let mut cmd = host.program().map_err(failed)?;
    cmd.args(["agent", "--detach"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd.status().map(|_| ()).map_err(failed)
}

fn line(host: &dyn Host) -> Result<Line, Fail> {
    let open = |stream: UnixStream| {
        let out = stream
            .try_clone()
            .map_err(|e| unavailable(&e.to_string()))?;
        Ok(Line {
            from: BufReader::new(stream),
            out,
        })
    };
    if let Some(stream) = connect(host) {
        return open(stream?);
    }
    start(host)?;
    let began = Instant::now();
    while began.elapsed() < START {
        if let Some(stream) = connect(host) {
            return open(stream?);
        }
        thread::sleep(Duration::from_millis(30));
    }
    Err(unavailable("it did not start"))
}

/// Sends one message and reads the first answer. An agent of another version is replaced.
pub fn ask(host: &dyn Host, body: Body) -> Result<(Value, Line), Fail> {
    if !host.is_signed() {
        return Err(Fail::new(
            Code::Unsigned,
            "The helper is not signed. Run: secret-steward setup",
        ));
    }
    let message = Message {
        version: VERSION.to_owned(),
        body,
    };
    for _ in 0..3 {
        let mut line = line(host)?;
        if wire::send(&mut line.out, &message).is_err() {
            thread::sleep(Duration::from_millis(50));
            continue;
        }
        match wire::receive::<Value>(&mut line.from) {
            Ok(v) if v["restart"] == true => thread::sleep(Duration::from_millis(100)),
            Ok(v) => return Ok((v, line)),
            Err(_) => {
                return Err(Fail::internal(
                    "The helper's background program stopped without an answer.",
                ));
            }
        }
    }
    Err(unavailable("it keeps restarting"))
}

/// Ends a running agent, without starting one.
pub fn quit(host: &dyn Host) {
    if let Some(Ok(mut stream)) = connect(host) {
        let _ = wire::send(
            &mut stream,
            &Message {
                version: VERSION.to_owned(),
                body: Body::Quit,
            },
        );
        let _ = wire::receive::<Value>(&mut BufReader::new(stream));
    }
}
