//! Checks a command before any value opens (D77): finds and reads its scripts, masks them, asks the checkers and hands
//! their answers to `steward_check::decide`.

use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    fs::{self, OpenOptions},
    io::{Read as _, Write as _},
    os::unix::fs::OpenOptionsExt as _,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Mutex, PoisonError, mpsc},
    thread,
    time::{Duration, Instant},
};

use base16ct::lower;
use serde::de::DeserializeOwned;
use sha2::{Digest as _, Sha256};
use steward_check::{
    case::{Answer, Case, Topic},
    decide::{Failed, Heard, Other, decide, unread_notes},
    files::{
        self, CHECKER_BYTES_MAX, FILE_BYTES_MAX, FILES_MAX, Planned, Use, cut_file, is_recipe_path,
        is_source_path,
    },
    job::{Checker, FirstLayer, Job, Llm, Read, RecipeFile, Request},
    layers::fallback,
};
use steward_core::{
    check::{Looked, Verdict},
    model::{Checkers, Meta, Session},
    plug::{LogFile, StoreError},
    question::{Finding, Tone},
    service::{RunAsk, Service},
};

use crate::host::Host;

/// All the reads of the scripts of one command, together.
const FILES_TIME: Duration = Duration::from_secs(2);
const CACHE_MAX: usize = 200;

/// The answers so far, by what was asked. A check that failed in part is not kept.
#[derive(Debug, Default)]
pub struct Looking {
    known: Mutex<VecDeque<(String, Looked)>>,
    /// One note for each session. None: it was told.
    advice: Mutex<HashMap<Session, Option<&'static str>>>,
}

#[derive(Clone)]
struct Text {
    text: String,
    sha256: String,
}

/// A regular file of at most `max` bytes, and no link. Opening a pipe would wait for a writer.
pub fn read_file(path: &Path, max: u64) -> Option<Vec<u8>> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(path)
        .ok()?;
    let about = file.metadata().ok()?;
    if !about.is_file() || about.len() > max {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(max + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= max).then_some(bytes)
}

/// Reads one script. A link named `q.sql` may lead to a key: what the path leads to is what counts.
fn read_script(path: &str) -> Option<Text> {
    let real = fs::canonicalize(path).ok()?;
    let real_name = real.to_str()?;
    if !is_source_path(real_name) && !is_recipe_path(real_name) {
        return None;
    }
    let bytes = read_file(&real, FILE_BYTES_MAX)?;
    Some(Text {
        sha256: lower::encode_string(&Sha256::digest(&bytes)),
        text: String::from_utf8(bytes).ok()?,
    })
}

/// Reads them side by side. One on a disk that does not answer is left out, not waited for.
fn read_scripts(plan: &[Planned]) -> BTreeMap<String, Text> {
    let (send, read) = mpsc::channel();
    let mut count = 0;
    // A recipe file is read once, while planning: the plan and the checks see the same text.
    for p in plan
        .iter()
        .filter(|p| p.usage == Use::Read && !is_recipe_path(&p.path))
        .take(FILES_MAX)
    {
        count += 1;
        let (send, path) = (send.clone(), p.path.clone());
        thread::spawn(move || {
            let text = read_script(&path);
            let _ = send.send((path, text));
        });
    }
    let end = Instant::now() + FILES_TIME;
    let mut out = BTreeMap::new();
    for _ in 0..count {
        let Ok((path, text)) = read.recv_timeout(end.saturating_duration_since(Instant::now()))
        else {
            break;
        };
        out.extend(text.map(|t| (path, t)));
    }
    out
}

/// A recipe file as it is on disk, and which file it is: the same file under a second name (`makefile` and `Makefile` on
/// a disk that does not tell case, or a hard link) gets the same answer as the first.
enum OnDisk {
    Absent,
    Unread,
    Found((u64, u64), Option<Text>),
}

fn on_disk(path: &str) -> OnDisk {
    use std::os::unix::fs::MetadataExt as _;
    // The link itself first: a link that leads nowhere is there for the runner, which fails on it, so it is named, not
    // skipped for the next name.
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return OnDisk::Absent,
        Err(_) => return OnDisk::Unread,
        Ok(_) => {}
    }
    match fs::metadata(path) {
        Ok(about) => OnDisk::Found((about.dev(), about.ino()), read_script(path)),
        Err(_) => OnDisk::Unread,
    }
}

/// Looks them up side by side, as the scripts are read: one on a disk that does not answer is not waited for.
fn look_up(paths: &[String]) -> BTreeMap<String, OnDisk> {
    let (send, read) = mpsc::channel();
    for path in paths {
        let (send, path) = (send.clone(), path.clone());
        thread::spawn(move || {
            let found = on_disk(&path);
            let _ = send.send((path, found));
        });
    }
    let end = Instant::now() + FILES_TIME;
    let mut out = BTreeMap::new();
    for _ in 0..paths.len() {
        let Ok((path, found)) = read.recv_timeout(end.saturating_duration_since(Instant::now()))
        else {
            break;
        };
        out.insert(path, found);
    }
    out
}

/// The fingerprint of an outside checker's file (D88).
pub fn fingerprint(path: &str) -> Option<String> {
    let real = fs::canonicalize(path).ok()?;
    read_file(&real, CHECKER_BYTES_MAX).map(|bytes| lower::encode_string(&Sha256::digest(&bytes)))
}

/// What an answer holds for: the command, what its scripts say and how its secrets are guarded. A hash, because the
/// command is not always masked.
fn key_of(
    ask: &RunAsk,
    secrets: &[Meta],
    plan: &[Planned],
    texts: &BTreeMap<String, Text>,
    shown: &BTreeMap<String, String>,
    checkers: &Checkers,
) -> String {
    let mut hash = Sha256::new();
    let mut add = |part: &str| {
        hash.update((part.len() as u64).to_le_bytes());
        hash.update(part);
    };
    add(&ask.command);
    add(&ask.folder);
    for m in secrets {
        add(&m.name);
        add(&m.description);
        add(m.level.words());
        for r in &m.rules {
            add(&format!("{} {:?} {}", r.id, r.kind, r.text));
        }
        add(&m.programs.join("\n"));
    }
    for p in plan {
        add(&p.path);
        add(texts.get(&p.path).map_or("", |t| &t.sha256));
        // Whether it could be masked, and so be shown.
        add(if shown.contains_key(&p.path) {
            "shown"
        } else {
            ""
        });
    }
    add(if checkers.jev_key.is_some() {
        "jev"
    } else {
        ""
    });
    lower::encode_string(&hash.finalize())
}

/// One job, tried once more when it fails (D11).
fn ask_twice(host: &dyn Host, job: &Job) -> Result<(Answer, Option<String>), String> {
    let ask = || {
        let reply = host.check(job)?;
        reply.answer.map(|a| (a, reply.sha256))
    };
    ask().or_else(|_| ask())
}

struct Asking<'a> {
    host: &'a dyn Host,
    case: &'a Case,
    home: String,
}

impl Asking<'_> {
    fn job(&self, checker: Checker, topic: Topic) -> Job {
        self.job_on(self.case.clone(), checker, topic)
    }

    fn job_on(&self, case: Case, checker: Checker, topic: Topic) -> Job {
        Job {
            checker,
            topic,
            case,
            home: self.home.clone(),
        }
    }

    /// The LLM checker. It is always there (D117).
    fn llm(&self, case: Case, topic: Topic) -> Result<Answer, String> {
        let checker = Checker::Llm(Llm::default());
        ask_twice(self.host, &self.job_on(case, checker, topic)).map(|(answer, _)| answer)
    }

    /// The order of `layers.rs`: the layer-1 checker first, and the LLM only about what it was not sure of (D8, D117).
    /// The outside checkers run beside them.
    fn all(&self, checkers: &Checkers) -> Heard {
        thread::scope(|s| {
            let others: Vec<_> = checkers
                .programs
                .iter()
                .map(|c| {
                    let path = c.path.clone();
                    let job = self.job(Checker::Program { path }, Topic::Leak);
                    (c, s.spawn(move || ask_twice(self.host, &job)))
                })
                .collect();
            let first_layer = checkers
                .jev_key
                .as_ref()
                .map(|key| FirstLayer::Jev { key: key.0.clone() });
            let asked = first_layer.map(|p| {
                let name = p.name().to_owned();
                let job = self.job(Checker::FirstLayer(p), Topic::Leak);
                ask_twice(self.host, &job).map_err(|why| Failed { name, why })
            });
            // Without layer 1, the LLM decides alone (D17).
            let (first, first_failed) = match asked {
                Some(Ok((answer, _))) => (Some(answer), None),
                Some(Err(failed)) => (None, Some(failed)),
                None => (None, None),
            };
            let open = fallback(self.case, first.as_ref());
            let rules = (!open.rules.is_empty()).then(|| {
                let case = Case {
                    rules: open.rules,
                    ..self.case.clone()
                };
                s.spawn(move || self.llm(case, Topic::Rules))
            });
            let leak = open.leak.then(|| self.llm(self.case.clone(), Topic::Leak));
            let gone = || "it stopped".to_owned();
            Heard {
                first,
                first_failed,
                leak,
                rules: rules.map(|t| t.join().unwrap_or_else(|_| Err(gone()))),
                others: others
                    .into_iter()
                    .map(|(c, t)| {
                        let said = t.join().unwrap_or_else(|_| Err(gone()));
                        let file = said.as_ref().ok().and_then(|(_, file)| file.clone());
                        Other {
                            name: c.name.clone(),
                            is_trusted: c.trusted.is_some() && c.trusted == file,
                            said: said.map(|(answer, _)| answer),
                        }
                    })
                    .collect(),
            }
        })
    }
}

/// When the checks themselves cannot run. That never counts as "fine": the person is asked.
fn nobody_looked(why: &str) -> Looked {
    Looked {
        verdict: Verdict::Ask(vec![Finding {
            tone: Tone::Unsure,
            label: "Could not check".to_owned(),
            text: format!("No check looked at this command: {why}"),
        }]),
        notes: Vec::new(),
        does: None,
        key: String::new(),
        is_unread: true,
    }
}

impl Looking {
    pub fn look(
        &self,
        host: &dyn Host,
        service: &Service,
        ask: &RunAsk,
        secrets: &[Meta],
        session: Option<Session>,
        is_allowed: &dyn Fn(&str) -> bool,
    ) -> Looked {
        let checkers = match service.checkers() {
            Ok(c) => c,
            Err(f) => return nobody_looked(&f.message),
        };
        let mask = |text: &str| service.mask_open(&ask.names, text, session);
        // A locked value that stands in the command itself cannot be found. Who wrote the command knew it already.
        let Ok((command, _)) = mask(&ask.command) else {
            return nobody_looked("the values could not be masked.");
        };
        let home = host.home().to_string_lossy().into_owned();
        // The program that finds the scripts is not signed and can be stopped by another program: when it gives no
        // answer, what ran is unknown and nobody may clear the command (rule 6).
        let read = Read {
            command: command.clone(),
            folder: ask.folder.clone(),
            home: home.clone(),
            recipes: BTreeMap::new(),
        };
        // A task runner's recipe says what runs: each one named is read once, masked like a script, and the planner asked
        // again with it.
        let mut recipe_texts: BTreeMap<String, Text> = BTreeMap::new();
        let mut by_file: Vec<((u64, u64), RecipeFile, Option<Text>)> = Vec::new();
        let look = |paths: &[String]| {
            let mut looked = look_up(paths);
            let mut out = BTreeMap::new();
            for path in paths {
                let found = match looked.remove(path) {
                    Some(OnDisk::Absent) => RecipeFile::Absent,
                    // Late, or there but not to be read: the runner would take it, so it is named.
                    None | Some(OnDisk::Unread) => RecipeFile::Unread,
                    Some(OnDisk::Found(id, text)) => {
                        let earlier = by_file.iter().find(|(f, _, _)| *f == id);
                        let (found, text) = if let Some((_, found, text)) = earlier {
                            (found.clone(), text.clone())
                        } else {
                            let masked = text.as_ref().and_then(|t| match mask(&t.text) {
                                Ok((masked, true)) => Some(masked),
                                _ => None,
                            });
                            let found = masked.map_or(RecipeFile::Unread, RecipeFile::Text);
                            let text = text.filter(|_| found != RecipeFile::Unread);
                            by_file.push((id, found.clone(), text.clone()));
                            (found, text)
                        };
                        if let Some(t) = text {
                            recipe_texts.insert(path.clone(), t);
                        }
                        found
                    }
                };
                out.insert(path.clone(), found);
            }
            out
        };
        let asked = files::plan_with_recipes(
            |recipes| {
                host.plan(&Read {
                    recipes: recipes.clone(),
                    ..read.clone()
                })
            },
            look,
        );
        let Ok(plan) = asked else {
            return nobody_looked("which scripts it runs could not be found.");
        };
        if let (Some(s), Some(note)) = (session, files::ending_note(&plan)) {
            self.advise(s, note);
        }
        let mut texts = read_scripts(&plan);
        texts.extend(
            recipe_texts
                .into_iter()
                .filter(|(path, _)| plan.iter().any(|p| p.usage == Use::Read && p.path == *path)),
        );
        // Masked whole before the cut, or a value across the cut would leave its first part. A script stays out while a
        // secret is locked: a value of that secret could be in it.
        let shown: BTreeMap<String, String> = texts
            .iter()
            .filter_map(|(path, t)| {
                let (text, is_whole) = mask(&t.text).ok()?;
                is_whole.then(|| (path.clone(), cut_file(&text)))
            })
            .collect();
        let key = key_of(ask, secrets, &plan, &texts, &shown, &checkers);
        if is_allowed(&key) {
            return Looked::allowed_once(unread_notes(&files::unread(&plan, &shown)).collect());
        }
        // An outside checker may change at any time, and nothing here would notice: it is asked every time.
        let is_kept = checkers.programs.is_empty();
        if let Some(known) = self.known(&key).filter(|_| is_kept) {
            return known;
        }
        let case = Case::new(command, secrets, files::shown(&plan, &shown));
        let asking = Asking {
            host,
            case: &case,
            home,
        };
        let heard = asking.all(&checkers);
        let decided = decide(&case, &heard, &files::unread(&plan, &shown));
        let does = matches!(decided.verdict, Verdict::Ask(_))
            .then(|| asking.llm(asking.case.clone(), Topic::Does).ok()?.does)
            .flatten();
        let looked = Looked {
            verdict: decided.verdict,
            notes: decided.notes,
            does,
            key: key.clone(),
            is_unread: plan.iter().any(|p| !texts.contains_key(&p.path)),
        };
        if !decided.is_partial && is_kept {
            self.remember(key, looked.clone());
        }
        looked
    }

    /// Keeps a note for a session that did not get it yet.
    fn advise(&self, session: Session, note: &'static str) {
        let mut advice = self.advice.lock().unwrap_or_else(PoisonError::into_inner);
        advice.entry(session).or_insert(Some(note));
    }

    /// The note this session has not seen, once.
    pub fn take_advice(&self, session: Option<Session>) -> Option<&'static str> {
        let mut advice = self.advice.lock().unwrap_or_else(PoisonError::into_inner);
        advice.get_mut(&session?)?.take()
    }

    fn known(&self, key: &str) -> Option<Looked> {
        let known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        known.iter().find(|(k, _)| k == key).map(|(_, l)| l.clone())
    }

    fn remember(&self, key: String, looked: Looked) {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        if known.len() >= CACHE_MAX {
            known.pop_front();
        }
        known.push_back((key, looked));
    }
}

/// Hands one request to the checking program and ends it when it is late. It gets no environment and no argument, and a new
/// empty folder below `below`.
pub fn ask_program<T: DeserializeOwned>(
    program: &Path,
    below: &Path,
    request: &Request,
) -> Result<T, String> {
    let time = match request {
        // Longer than any checker gets inside it.
        Request::Ask(_) => Duration::from_secs(25),
        // It takes milliseconds, or for ever.
        Request::Plan(_) => Duration::from_secs(3),
    };
    let folder = tempfile::Builder::new()
        .prefix("check")
        .tempdir_in(below)
        .map_err(|_| "there is no folder for it".to_owned())?;
    let request = serde_json::to_vec(request).map_err(|e| e.to_string())?;
    let mut child = Command::new(program)
        .env_clear()
        .current_dir(folder.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "the checking program did not start".to_owned())?;
    let (Some(mut to), Some(mut from)) = (child.stdin.take(), child.stdout.take()) else {
        return Err("the checking program has no pipe".to_owned());
    };
    thread::spawn(move || to.write_all(&request));
    let (send, read) = mpsc::channel();
    thread::spawn(move || {
        let mut out = Vec::new();
        let _ = from.read_to_end(&mut out);
        let _ = send.send(out);
    });
    let out = read.recv_timeout(time);
    if out.is_err() {
        let _ = child.kill();
    }
    match (out, child.wait()) {
        (Ok(out), Ok(status)) if status.success() => {
            serde_json::from_slice(&out).map_err(|_| "its answer cannot be read".to_owned())
        }
        (Err(_), _) => Err("it took too long".to_owned()),
        _ => Err("the checking program failed".to_owned()),
    }
}

/// The log of commands as a file. It is sealed with a key in the store, so reading it here tells nothing.
#[derive(Debug)]
pub struct SealedLog(pub PathBuf);

impl LogFile for SealedLog {
    fn read(&self) -> Option<Vec<u8>> {
        // Any program of the user can put a pipe or a link to something endless there.
        read_file(&self.0, 20_000_000)
    }
    fn write(&self, sealed: &[u8]) -> Result<(), StoreError> {
        // Written beside it and moved over it: half a log is no log.
        let failed = |e: std::io::Error| StoreError(e.to_string());
        let folder = self.0.parent().unwrap_or(Path::new("/"));
        let mut new = tempfile::NamedTempFile::new_in(folder).map_err(failed)?;
        new.write_all(sealed).map_err(failed)?;
        new.persist(&self.0).map_err(|e| failed(e.error))?;
        Ok(())
    }
}
