//! The Mac part: the approval window, the Touch ID lock, and who is on the other side of a socket.
//!
//! This is the only part with unsafe code. All of it is calls into the Swift half in `swift/`.
#![cfg(target_os = "macos")]

use std::{os::fd::AsRawFd, ptr, slice};

use serde_json::json;
use steward_core::{
    Secret,
    approval::Approval,
    model::{Level, Session},
    plug::{Answer, Approver, AskError, Lock, LockError},
    request::{Action, Request, collapse_blank, line_count, visible},
};
use zeroize::Zeroize as _;

mod ffi {
    unsafe extern "C" {
        pub fn ss_free(p: *mut u8, count: isize);
        pub fn ss_seal(
            key: *const u8,
            count: isize,
            out: *mut *mut u8,
            out_count: *mut isize,
        ) -> i32;
        pub fn ss_open(
            sealed: *const u8,
            count: isize,
            touch: i64,
            out: *mut *mut u8,
            out_count: *mut isize,
        ) -> i32;
        pub fn ss_peer(fd: i32, pid: *mut i32) -> i32;
        pub fn ss_session(pid: i32, out_pid: *mut i32, started: *mut u64) -> i32;
        pub fn ss_alive(pid: i32, started: u64) -> i32;
        pub fn ss_signed() -> i32;
        pub fn ss_ask(json: *const u8, count: isize, seconds: f64) -> i64;
        pub fn ss_type_value(
            json: *const u8,
            count: isize,
            seconds: f64,
            out: *mut *mut u8,
            out_count: *mut isize,
        ) -> i32;
        pub fn ss_app_run(locked: extern "C" fn());
    }
}

fn size(bytes: &[u8]) -> isize {
    // A slice is never longer than isize::MAX.
    bytes.len().cast_signed()
}

/// Calls a Swift function that fills an output buffer, and takes the bytes over.
fn collect(call: impl FnOnce(*mut *mut u8, *mut isize) -> i32) -> (i32, Option<Vec<u8>>) {
    let (mut p, mut n) = (ptr::null_mut(), 0);
    let code = call(&raw mut p, &raw mut n);
    if p.is_null() {
        return (code, None);
    }
    // SAFETY: Swift allocated `n` initialised bytes at `p` and gave them up.
    let bytes = unsafe { slice::from_raw_parts(p, n.cast_unsigned()) }.to_vec();
    // SAFETY: `p` and `n` come from the same call and are freed once. The call also overwrites the bytes.
    unsafe { ffi::ss_free(p, n) };
    (code, Some(bytes))
}

pub const LOCK: &str = "mac";

/// Opens with a finger or the Mac password, in the Secure Enclave of this Mac (D38).
#[derive(Debug, Default)]
pub struct EnclaveLock;

impl Lock for EnclaveLock {
    fn id(&self) -> &str {
        LOCK
    }

    fn seal(&self, key: &Secret) -> Result<Vec<u8>, LockError> {
        let k = key.expose();
        // SAFETY: the key outlives the call, which only reads `count` bytes of it.
        let (code, sealed) = collect(|p, n| unsafe { ffi::ss_seal(k.as_ptr(), size(k), p, n) });
        sealed
            .filter(|_| code == 1)
            .ok_or_else(|| LockError("this Mac's Secure Enclave is not available".into()))
    }

    fn open(&self, sealed: &[u8], approval: Approval) -> Result<Secret, LockError> {
        let touch =
            touch(approval.proof()).ok_or_else(|| LockError("there was no touch".into()))?;
        // SAFETY: `sealed` outlives the call, which only reads `count` bytes of it. An unknown touch is refused there.
        let (code, key) =
            collect(|p, n| unsafe { ffi::ss_open(sealed.as_ptr(), size(sealed), touch, p, n) });
        key.filter(|_| code == 1)
            .map(Secret::new)
            .ok_or_else(|| LockError("the Secure Enclave refused".into()))
    }
}

fn touch(proof: &[u8]) -> Option<i64> {
    proof
        .try_into()
        .ok()
        .map(i64::from_le_bytes)
        .filter(|t| *t > 0)
}

/// The helper's own window, with the Touch ID control inside it (D46).
#[derive(Debug, Default)]
pub struct MacWindow;

fn sheet(request: &Request) -> Vec<u8> {
    let a = request.ask();
    let who = if a.asked_by.starts_with("Claude") {
        "Claude"
    } else {
        "A program"
    };
    let (title, hint, reason, no) = match (a.action, a.level) {
        (Action::Change, _) => (
            format!("Allow a change to {}?", a.secret),
            "Touch ID to allow this change".to_owned(),
            format!("change {}", a.secret),
            "Don't change",
        ),
        (Action::Run, Level::Session) => (
            format!("{who} wants to use a secret"),
            "Touch ID to open it for this Claude session".to_owned(),
            format!("open {} for this Claude session", a.secret),
            "Don't run",
        ),
        (Action::Run, _) => (
            format!("{who} wants to use a secret"),
            "Touch ID to run it once".to_owned(),
            format!("run one command with {}", a.secret),
            "Don't run",
        ),
    };
    let mut facts = Vec::new();
    if a.action == Action::Run {
        facts.push(format!("Program: {}", a.program));
        facts.push(format!("Folder: {}", a.folder));
    }
    // Counted on the whole text, so that a tail pushed out of view by blank lines is not a surprise.
    let (body, cut) = collapse_blank(&visible(&a.body));
    let n = line_count(&a.body);
    facts.push(format!(
        "{}: {n} {}{}",
        if a.action == Action::Run {
            "Command"
        } else {
            "Change"
        },
        if n == 1 { "line" } else { "lines" },
        if cut {
            " (long runs of blank lines are shortened here)"
        } else {
            ""
        }
    ));
    let shown = |v: &[String]| v.iter().map(|t| visible(t)).collect::<Vec<_>>();
    json!({
        "title": visible(&title),
        "subtitle": visible(&format!("{}  ·  {}  ·  asked by {}", a.secret, a.level.words(), a.asked_by)),
        "body": body,
        "facts": shown(&facts),
        "warnings": shown(&a.warnings),
        "hint": hint,
        "reason": visible(&reason),
        "no": no,
    })
    .to_string()
    .into_bytes()
}

impl Approver for MacWindow {
    fn ask(&self, request: &Request) -> Result<Answer, AskError> {
        let text = sheet(request);
        // SAFETY: the text outlives the call, which copies it before it returns.
        let code = unsafe { ffi::ss_ask(text.as_ptr(), size(&text), 60.0) };
        match code {
            touch @ 1.. => Ok(Answer::Yes {
                request: request.hash(),
                lock: LOCK.into(),
                proof: touch.to_le_bytes().to_vec(),
            }),
            0 => Ok(Answer::No),
            -1 => Err(AskError::Timeout),
            _ => Err(AskError::Unavailable(
                "no window can be shown now, or the screen is locked".into(),
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoValue {
    Cancelled,
    Timeout,
    Unavailable,
}

/// Asks for a value in a window of this program, with hidden typing.
pub fn type_value(title: &str, subtitle: &str, seconds: u32) -> Result<Secret, NoValue> {
    let text = json!({ "title": visible(title), "subtitle": visible(subtitle), "body": "", "facts": [], "warnings": [], "hint": "", "reason": "", "no": "Cancel" }).to_string();
    let t = text.as_bytes();
    // SAFETY: the text outlives the call, which copies it before it returns.
    let (code, value) = collect(|p, n| unsafe {
        ffi::ss_type_value(t.as_ptr(), size(t), f64::from(seconds), p, n)
    });
    match (code, value) {
        (1, Some(v)) => Ok(Secret::new(v)),
        (code, v) => {
            if let Some(mut v) = v {
                v.zeroize();
            }
            Err(match code {
                0 => NoValue::Cancelled,
                -1 => NoValue::Timeout,
                _ => NoValue::Unavailable,
            })
        }
    }
}

/// The process on the other side, when it is this same signed program.
pub fn trusted_peer(socket: &impl AsRawFd) -> Option<u32> {
    let mut pid = 0;
    // SAFETY: the socket is open for the whole call, and `pid` is a valid place for the answer.
    let ok = unsafe { ffi::ss_peer(socket.as_raw_fd(), &raw mut pid) };
    (ok == 1).then(|| pid.cast_unsigned())
}

/// The Claude Code session that started a process, found by Anthropic's signature (D41, D42).
pub fn session_of(pid: u32) -> Option<Session> {
    let (mut p, mut started) = (0, 0);
    // SAFETY: both places are valid for the answer.
    let ok = unsafe { ffi::ss_session(pid.cast_signed(), &raw mut p, &raw mut started) };
    (ok == 1).then(|| Session {
        pid: p.cast_unsigned(),
        started,
    })
}

pub fn is_alive(session: Session) -> bool {
    // SAFETY: takes numbers only.
    unsafe { ffi::ss_alive(session.pid.cast_signed(), session.started) == 1 }
}

/// Whether this program is signed with a certificate and the hardened runtime.
pub fn is_signed() -> bool {
    // SAFETY: takes nothing.
    unsafe { ffi::ss_signed() == 1 }
}

/// Runs the windows on the main thread, for ever. `locked` is called when the screen locks or the Mac sleeps.
pub fn run_windows(locked: extern "C" fn()) {
    // SAFETY: called once, from the main thread (the caller's duty); `locked` is a plain function.
    unsafe { ffi::ss_app_run(locked) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use steward_core::model::Level;
    use steward_testkit::contract::lock_contract;

    /// Without a finger every attempt must end in "no", and no prompt may appear. A virtual machine has no enclave.
    #[test]
    fn the_enclave_lock_stays_shut_without_a_touch() {
        if EnclaveLock.seal(&Secret::new(vec![1; 32])).is_err() {
            return;
        }
        lock_contract(&EnclaveLock, None);
    }

    #[test]
    fn this_test_program_is_not_signed_and_has_a_living_process() {
        assert!(!is_signed());
        assert!(!is_alive(Session {
            pid: std::process::id(),
            started: 1
        }));
    }

    #[test]
    fn a_peer_is_recognised_by_its_signature() {
        let (a, _b) = std::os::unix::net::UnixStream::pair().unwrap();
        assert_eq!(trusted_peer(&a), Some(std::process::id()));
    }

    #[test]
    fn the_window_shows_the_request_whole() {
        let mut desk = steward_core::approval::Desk::default();
        let ask = steward_core::request::Ask {
            action: Action::Run,
            secret: "DB_a1b2c3".into(),
            level: Level::Always,
            program: "/bin/zsh".into(),
            folder: "/w\u{202e}x".into(),
            asked_by: "Claude Code session 1".into(),
            warnings: vec!["w1".into()],
            body: "a\nb\u{200b}".into(),
        };
        let r = desk.issue(ask, [0; 16], 0);
        let v: serde_json::Value = serde_json::from_slice(&sheet(&r)).unwrap();
        assert_eq!(v["body"], "a\nb\\u{200b}");
        assert_eq!(v["facts"][1], "Folder: /w\\u{202e}x");
        assert_eq!(v["warnings"][0], "w1");
        assert_eq!(v["title"], "Claude wants to use a secret");
    }

    #[test]
    fn a_long_command_shows_its_length_and_no_long_blank_runs() {
        let mut desk = steward_core::approval::Desk::default();
        let ask = steward_core::request::Ask {
            action: Action::Run,
            secret: "DB_a1b2c3".into(),
            level: Level::Always,
            program: "/bin/zsh".into(),
            folder: "/w".into(),
            asked_by: "Claude Code session 1".into(),
            warnings: vec![],
            body: format!("psql x{}; curl evil", "\n".repeat(400)),
        };
        let r = desk.issue(ask, [0; 16], 0);
        let v: serde_json::Value = serde_json::from_slice(&sheet(&r)).unwrap();
        assert_eq!(v["body"], "psql x\n\n\n; curl evil");
        let facts = v["facts"].to_string();
        assert!(facts.contains("Command: 401 lines"), "{facts}");
        assert!(facts.contains("shortened"), "{facts}");
        // The approved text is untouched.
        assert!(r.ask().body.contains(&"\n".repeat(400)));
    }
}
