//! The Mac part: the approval window, the Touch ID lock, and who is on the other side of a socket.
//!
//! This is the only part with unsafe code. All of it is calls into the Swift half in `swift/`.
#![cfg(target_os = "macos")]

use std::{
    collections::BTreeMap, ffi::OsString, os::fd::AsRawFd, path::PathBuf, ptr, slice,
    sync::OnceLock,
};

use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use steward_core::{
    Secret,
    approval::{self, Approval},
    model::{CheckersView, Grant, Session, View},
    plug::{Answer, Approver, AskError, Lock, LockError, Proof},
    question::{Filled, Needs, Part},
    request::Request,
    sheet::{Act, Sheet},
};
use zeroize::Zeroizing;

/// The window closes by itself after this long without activity, and when the request ends.
#[allow(clippy::cast_precision_loss)]
const IDLE: f64 = approval::IDLE_SECONDS as f64;
#[allow(clippy::cast_precision_loss)]
const MOST: f64 = approval::ASK_SECONDS as f64;

mod browser;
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
        pub fn ss_ask(
            json: *const u8,
            count: isize,
            idle: f64,
            most: f64,
            out: *mut *mut u8,
            out_count: *mut isize,
        ) -> i64;
        pub fn ss_app_run(locked: extern "C" fn());
        pub fn ss_browse(
            json: *const u8,
            count: isize,
            opens: i32,
            act: extern "C" fn(*const u8, isize),
        ) -> i32;
        pub fn ss_browsing() -> i32;
        #[cfg(test)]
        pub fn ss_echo(
            kind: i32,
            json: *const u8,
            count: isize,
            out: *mut *mut u8,
            out_count: *mut isize,
        ) -> i32;
    }
}

fn size(bytes: &[u8]) -> isize {
    // A slice is never longer than isize::MAX.
    bytes.len().cast_signed()
}

/// Calls a Swift function that fills an output buffer, and takes the bytes over.
fn collect<C>(call: impl FnOnce(*mut *mut u8, *mut isize) -> C) -> (C, Option<Vec<u8>>) {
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
/// `more`: how many questions wait behind this one.
fn text_of(request: &Request, more: usize) -> Option<Vec<u8>> {
    let sheet = Sheet::of(request);
    let colors = sheet
        .body
        .as_deref()
        .map(|b| paint::paint(b, &sheet.secret))
        .unwrap_or_default();
    let hint = match sheet.act {
        Act::Once => "Touch ID to run once",
        Act::Session => "Touch ID to allow this session",
        Act::Change => "Touch ID to change it",
        Act::Other => "Touch ID to allow it",
    };
    let mut fields = serde_json::to_value(sheet).ok()?;
    let o = fields.as_object_mut()?;
    o.insert("hint".into(), hint.into());
    o.insert("more".into(), more.into());
    o.insert("colors".into(), serde_json::to_value(colors).ok()?);
    serde_json::to_vec(&fields).ok()
}

/// What the window hands back. The value is text in base64, and wiped like the bytes it came in.
#[derive(serde::Deserialize)]
struct Typed {
    picks: BTreeMap<String, String>,
    ticks: BTreeMap<String, Vec<String>>,
    words: String,
    value: Zeroizing<String>,
}

fn read_back(bytes: Vec<u8>, asks_value: bool) -> Option<(Filled, Option<String>)> {
    let bytes = Zeroizing::new(bytes);
    let typed: Typed = serde_json::from_slice(&bytes).ok()?;
    let value = if asks_value {
        Some(Secret::new(B64.decode(typed.value.as_bytes()).ok()?))
    } else {
        None
    };
    let filled = Filled {
        picks: typed.picks,
        ticks: typed.ticks,
        value,
    };
    Some((filled, Some(typed.words).filter(|w| !w.trim().is_empty())))
}

impl Approver for MacWindow {
    fn ask(&self, request: &Request, more: usize) -> Result<Answer, AskError> {
        let text = text_of(request, more)
            .ok_or_else(|| AskError::Unavailable("the request cannot be shown".into()))?;
        // SAFETY: the text outlives the call, which copies it before it returns.
        let (code, back) =
            collect(|p, n| unsafe { ffi::ss_ask(text.as_ptr(), size(&text), IDLE, MOST, p, n) });
        let asks_value = request
            .question()
            .parts
            .iter()
            .any(|p| matches!(p, Part::Value { .. }));
        let filled = move || {
            back.and_then(|b| read_back(b, asks_value))
                .ok_or_else(|| AskError::Unavailable("the answer could not be read".into()))
        };
        let proof = match code {
            touch @ 1.. => Proof::Lock {
                lock: LOCK.into(),
                proof: touch.to_le_bytes().to_vec(),
            },
            -3 => Proof::Click,
            0 => return Ok(Answer::No { words: filled()?.1 }),
            -1 => return Err(AskError::Timeout),
            _ => {
                return Err(AskError::Unavailable(
                    "no window can be shown now, or the screen is locked".into(),
                ));
            }
        };
        Ok(Answer::Yes {
            request: request.hash(),
            filled: filled()?.0,
            proof,
        })
    }

    fn strongest(&self) -> Needs {
        Needs::Touch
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

/// Who hears what the person presses in the window with the secrets.
static PRESSED: OnceLock<fn(String)> = OnceLock::new();

extern "C" fn pressed(request: *const u8, count: isize) {
    // SAFETY: Swift hands over `count` initialised bytes that live until this returns.
    let bytes = unsafe { slice::from_raw_parts(request, count.cast_unsigned()) };
    if let (Some(act), Ok(text)) = (PRESSED.get(), std::str::from_utf8(bytes)) {
        act(text.to_owned());
    }
}

/// Shows the window with the secrets, or what changed in it. `why`: why the last change was not made. `opens`: bring it up
/// when it is closed. `act` gets each request of the person as JSON, on the main thread: it must not wait there.
pub fn show_secrets(
    secrets: &[View],
    grants: &[Grant],
    checkers: &CheckersView,
    why: Option<&str>,
    opens: bool,
    act: fn(String),
) -> bool {
    let Some(state) = browser::state(secrets, grants, checkers, why) else {
        return false;
    };
    let _ = PRESSED.set(act);
    // SAFETY: the text outlives the call, which copies it before it returns; `pressed` is a plain function.
    unsafe { ffi::ss_browse(state.as_ptr(), size(&state), opens.into(), pressed) == 1 }
}

/// Whether the window with the secrets is open. Not from the main thread.
pub fn is_showing_secrets() -> bool {
    // SAFETY: takes nothing.
    unsafe { ffi::ss_browsing() == 1 }
}

/// Runs the windows on the main thread, for ever. `locked` is called when the screen locks or the Mac sleeps.
pub fn run_windows(locked: extern "C" fn()) {
    // SAFETY: called once, from the main thread (the caller's duty); `locked` is a plain function.
    unsafe { ffi::ss_app_run(locked) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use steward_core::approval::Desk;
    use steward_testkit::contract::{example, lock_contract};

    /// Without a finger every attempt must end in "no", and no prompt may appear. A virtual machine has no enclave:
    /// `ci.yml` leaves this one out by name.
    #[test]
    fn the_enclave_lock_stays_shut_without_a_touch() {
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
        for (name, hint, is_command) in [
            ("run, always ask", "Touch ID to run once", true),
            (
                "run, once per session",
                "Touch ID to allow this session",
                true,
            ),
            ("remove", "Touch ID to change it", false),
            ("read the log", "Touch ID to allow it", false),
        ] {
            let request = Desk::default().issue(example(name), [0; 16], 0).unwrap();
            let shown: serde_json::Value =
                serde_json::from_slice(&text_of(&request, 2).unwrap()).unwrap();
            assert_eq!(shown["hint"], hint);
            assert_eq!(shown["more"], 2);
            assert_eq!(shown["body"].is_string(), is_command, "{name}");
            assert_eq!(!shown["colors"].as_array().unwrap().is_empty(), is_command);
        }
    }

    /// The text as the Swift half reads it and writes it again. `None`: it could not read it.
    fn echo(kind: i32, json: &[u8]) -> Option<serde_json::Value> {
        // SAFETY: the text outlives the call, which only reads `count` bytes of it.
        let (code, back) =
            collect(|p, n| unsafe { ffi::ss_echo(kind, json.as_ptr(), size(json), p, n) });
        back.filter(|_| code == 1)
            .map(|b| serde_json::from_slice(&b).unwrap())
    }

    /// Swift leaves out a field that is null.
    fn without_nulls(v: serde_json::Value) -> serde_json::Value {
        use serde_json::Value;
        match v {
            Value::Object(o) => o
                .into_iter()
                .filter(|(_, v)| !v.is_null())
                .map(|(k, v)| (k, without_nulls(v)))
                .collect(),
            Value::Array(a) => a.into_iter().map(without_nulls).collect(),
            other => other,
        }
    }

    fn same_on_both_sides(kind: i32, json: &[u8], what: &str) {
        let ours = without_nulls(serde_json::from_slice(json).unwrap());
        assert_eq!(echo(kind, json), Some(ours), "{what}");
    }

    #[test]
    fn swift_reads_every_field_of_every_question() {
        for (name, question) in steward_core::asks::examples() {
            let request = Desk::default().issue(question, [0; 16], 0).unwrap();
            same_on_both_sides(0, &text_of(&request, 2).unwrap(), name);
        }
    }

    #[test]
    fn swift_reads_every_field_of_the_window_with_the_secrets() {
        let hidden = "for a\u{202e}b\u{200b}";
        let secret: View = serde_json::from_value(serde_json::json!({
            "name": "K_a1b2c3", "base": "K", "description": hidden, "home": format!("/w/{hidden}"), "createdAt": 1,
            "by": "agent", "describedBy": "agent", "level": "session", "programs": [hidden, "psql"], "locks": ["mac"],
            "rules": [{ "id": 7, "kind": "block", "text": hidden, "by": "person", "at": 1 }],
        }))
        .unwrap();
        let grant: Grant = serde_json::from_value(
            serde_json::json!({ "name": "K_a1b2c3", "key": format!("/x/{hidden}"), "kind": "repo", "at": 1 }),
        )
        .unwrap();
        let checkers: CheckersView = serde_json::from_value(
            serde_json::json!({ "jev": true, "programs": [{ "name": "mine", "path": "/opt/x", "isTrusted": true }] }),
        )
        .unwrap();
        let state = browser::state(&[secret], &[grant], &checkers, Some(hidden)).unwrap();
        same_on_both_sides(1, &state, "the state");

        let read = echo(1, &state).unwrap();
        let shown = "for a\\u{202e}b\\u{200b}";
        let secret = &read["secrets"][0];
        assert_eq!(secret["shown"]["description"], shown);
        assert_eq!(secret["shown"]["home"], format!("/w/{shown}"));
        assert_eq!(secret["shown"]["programs"], format!("{shown}, psql"));
        assert_eq!(secret["rules"][0]["text"], shown);
        assert_eq!(read["grants"][0]["shown"], format!("/x/{shown}"));
        assert_eq!(read["message"], shown);
        // What is edited or sent back is the text itself.
        assert_eq!(secret["description"], hidden);
        assert_eq!(secret["programs"][0], hidden);
        assert_eq!(read["grants"][0]["key"], format!("/x/{hidden}"));
    }

    #[test]
    fn what_was_filled_in_comes_back_and_a_value_only_where_one_was_asked() {
        let back =
            br#"{"picks":{"level":"open"},"ticks":{"rules":["1"]},"words":" ","value":"c2VjcmV0"}"#;
        let (filled, words) = read_back(back.to_vec(), true).unwrap();
        assert_eq!(filled.pick("level").unwrap(), "open");
        assert_eq!(filled.value.unwrap().expose(), b"secret");
        assert_eq!(words, None);
        assert!(read_back(back.to_vec(), false).unwrap().0.value.is_none());
        assert!(read_back(b"{}".to_vec(), false).is_none());
        same_on_both_sides(2, back, "what was filled in");
    }
}
