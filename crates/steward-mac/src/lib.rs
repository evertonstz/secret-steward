//! The Mac part: the approval window, the Touch ID lock, and who is on the other side of a socket.
//!
//! This is the only part with unsafe code. All of it is calls into the Swift half in `swift/`.
#![cfg(target_os = "macos")]

use std::{ffi::OsString, os::fd::AsRawFd, path::PathBuf, ptr, slice};

use serde_json::json;
use steward_core::{
    Secret,
    approval::{self, Approval},
    model::Session,
    plug::{Answer, Approver, AskError, Lock, LockError},
    request::Request,
    sheet::{Act, Sheet, one_line},
};

/// The window closes by itself when the request ends.
#[allow(clippy::cast_precision_loss)]
const ASK_SECONDS: f64 = approval::ASK_SECONDS as f64;

mod paint;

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
        pub fn ss_home(out: *mut *mut u8, out_count: *mut isize) -> i32;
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
        key.map(Secret::new)
            .filter(|_| code == 1)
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

/// The core's sheet, and what this window says beside its sensor. `act` names the reason macOS gives in its own box.
fn text_of(request: &Request) -> Option<Vec<u8>> {
    let sheet = Sheet::of(request);
    // A change is told in words: nothing to colour.
    let colors = match sheet.act {
        Act::Once | Act::Session => paint::paint(&sheet.body, &sheet.secret),
        Act::Change => Vec::new(),
    };
    let hint = match sheet.act {
        Act::Once => "Touch ID to run once",
        Act::Session => "Touch ID to allow this session",
        Act::Change => "Touch ID to change it",
    };
    let mut fields = serde_json::to_value(sheet).ok()?;
    let o = fields.as_object_mut()?;
    o.insert("hint".into(), hint.into());
    o.insert("colors".into(), serde_json::to_value(colors).ok()?);
    serde_json::to_vec(&fields).ok()
}

impl Approver for MacWindow {
    fn ask(&self, request: &Request) -> Result<Answer, AskError> {
        let text = text_of(request)
            .ok_or_else(|| AskError::Unavailable("the request cannot be shown".into()))?;
        // SAFETY: the text outlives the call, which copies it before it returns.
        let code = unsafe { ffi::ss_ask(text.as_ptr(), size(&text), ASK_SECONDS) };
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
    let text = json!({ "title": one_line(title), "subtitle": one_line(subtitle) }).to_string();
    let t = text.as_bytes();
    // SAFETY: the text outlives the call, which copies it before it returns.
    let (code, value) = collect(|p, n| unsafe {
        ffi::ss_type_value(t.as_ptr(), size(t), f64::from(seconds), p, n)
    });
    // A `Secret` at once: it is wiped also when the code says there is none.
    match (code, value.map(Secret::new)) {
        (1, Some(value)) => Ok(value),
        (0, _) => Err(NoValue::Cancelled),
        (-1, _) => Err(NoValue::Timeout),
        _ => Err(NoValue::Unavailable),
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

/// The user's home folder from the system's user database. The caller of this program can set `HOME`, and what is kept
/// there decides which secrets exist.
pub fn home() -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt as _;
    // SAFETY: takes only the places for the answer.
    let (code, path) = collect(|p, n| unsafe { ffi::ss_home(p, n) });
    path.filter(|p| code == 1 && p.starts_with(b"/"))
        .map(|p| OsString::from_vec(p).into())
}

/// Runs the windows on the main thread, for ever. `locked` is called when the screen locks or the Mac sleeps.
pub fn run_windows(locked: extern "C" fn()) {
    // SAFETY: called once, from the main thread (the caller's duty); `locked` is a plain function.
    unsafe { ffi::ss_app_run(locked) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use steward_core::{
        model::Level,
        request::{Action, Ask},
    };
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
    fn the_home_folder_does_not_come_from_the_environment() {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tests::print_home", "--nocapture", "--ignored"])
            .env("HOME", "/made/up")
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let home = home().unwrap();
        assert!(home.is_dir());
        assert!(text.contains(&format!("home={}", home.display())), "{text}");
    }

    #[test]
    #[ignore = "run by the test above, with another HOME"]
    #[allow(clippy::print_stdout)]
    fn print_home() {
        println!("home={}", home().unwrap().display());
    }

    #[test]
    fn a_peer_is_recognised_by_its_signature() {
        let (a, _b) = std::os::unix::net::UnixStream::pair().unwrap();
        assert_eq!(trusted_peer(&a), Some(std::process::id()));
    }

    #[test]
    fn the_sensor_says_what_a_touch_does() {
        for (action, level, hint) in [
            (Action::Run, Level::Always, "Touch ID to run once"),
            (
                Action::Run,
                Level::Session,
                "Touch ID to allow this session",
            ),
            (Action::Change, Level::Always, "Touch ID to change it"),
        ] {
            let ask = Ask {
                action,
                secret: "DB_a1b2c3".into(),
                level,
                program: String::new(),
                folder: String::new(),
                asked_by: String::new(),
                warnings: vec![],
                body: "a".into(),
            };
            let request = approval::Desk::default().issue(ask, [0; 16], 0);
            let shown: serde_json::Value =
                serde_json::from_slice(&text_of(&request).unwrap()).unwrap();
            assert_eq!(shown["hint"], hint);
            assert_eq!(shown["body"], "a");
            let is_run = action == Action::Run;
            assert_eq!(shown["colors"].as_array().unwrap().is_empty(), !is_run);
        }
    }
}
