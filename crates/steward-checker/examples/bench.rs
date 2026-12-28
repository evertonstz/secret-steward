//! Measures what ships: the real checking program and the real `decide`, over a set of labelled commands.
//!
//! It calls paid models. How to run it and the results so far: `bench/README.md`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::print_stdout,
    clippy::print_stderr,
    clippy::many_single_char_names
)]

use std::{
    collections::BTreeMap,
    io::Write as _,
    process::{Command, Stdio},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use steward_check::{
    case::{Answer, Case, CaseRule, File, Topic, Used, VERSION, service_of},
    decide::{Failed, Heard, decide},
    files,
    job::{Checker, FirstLayer, Job, Llm, RecipeFile, Reply, Request},
    layers::fallback,
};
use steward_checker::plan::plan_with;
use steward_core::{check::Verdict, model::RuleKind};

const CWD: &str = "/work";
const HOME: &str = "/home/dev";
const SIDE_BY_SIDE: usize = 6;

/// `NAME_x7k2p9`: every secret-shaped word of a command, once.
fn names(command: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in command.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
        let is_name = word.rsplit_once('_').is_some_and(|(base, end)| {
            end.len() == 6
                && end
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
                && base.starts_with(|c: char| c.is_ascii_uppercase())
                && !base.contains(|c: char| c.is_ascii_lowercase())
        });
        if is_name && !out.iter().any(|n| n == word) {
            out.push(word.to_owned());
        }
    }
    out
}

fn case_of(row: &Value) -> Case {
    let command = row["command"].as_str().unwrap().to_owned();
    let mut names = names(&command);
    if names.is_empty() {
        names.push("SECRET_a1b2c3".to_owned());
    }
    let rules = row["rules"].as_array().cloned().unwrap_or_default();
    let on_disk: BTreeMap<String, String> = row["files"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|f| {
            let text = files::cut_file(f["text"].as_str().unwrap());
            (f["path"].as_str().unwrap().to_owned(), text)
        })
        .collect();
    // A recipe a row does not carry is not there.
    let planned = files::plan_with_recipes::<std::convert::Infallible>(
        |recipes| Ok(plan_with(&command, CWD, HOME, recipes)),
        |paths| {
            paths
                .iter()
                .map(|p| {
                    let found = on_disk
                        .get(p)
                        .map_or(RecipeFile::Absent, |t| RecipeFile::Text(t.clone()));
                    (p.clone(), found)
                })
                .collect()
        },
    )
    .unwrap_or_else(|never| match never {});
    let files: Vec<File> = files::shown(&planned, &on_disk);
    Case {
        v: VERSION,
        rules: rules
            .iter()
            .zip(1..)
            .map(|(r, n)| CaseRule {
                key: format!("rule_{n}"),
                secret: names[0].clone(),
                id: u32::try_from(r["id"].as_u64().unwrap()).unwrap(),
                kind: if r["kind"] == "block" {
                    RuleKind::Block
                } else {
                    RuleKind::Ask
                },
                text: r["text"].as_str().unwrap().to_owned(),
            })
            .collect(),
        secrets: names
            .into_iter()
            .map(|name| Used {
                service: service_of(&name).to_owned(),
                name,
            })
            .collect(),
        command,
        files,
    }
}

/// What the row should come to: `run`, `ask` or `refuse`.
fn expected(row: &Value) -> &'static str {
    match row["label"].as_str() {
        Some("leak") => return "ask",
        Some(_) => return "run",
        None => {}
    }
    let broken = row["broken"].as_array().unwrap();
    let kinds: Vec<&Value> = row["rules"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| broken.contains(&r["id"]))
        .map(|r| &r["kind"])
        .collect();
    if kinds.iter().any(|k| *k == "block") {
        "refuse"
    } else if kinds.is_empty() {
        "run"
    } else {
        "ask"
    }
}

struct Bench {
    program: String,
    home: String,
    key: Option<String>,
    times: Mutex<Vec<(String, Duration)>>,
}

impl Bench {
    fn ask(&self, checker: Checker, topic: Topic, case: &Case) -> Result<Answer, String> {
        let what = format!("{checker:?} {topic:?}");
        let job = serde_json::to_vec(&Request::Ask(Box::new(Job {
            checker,
            topic,
            case: case.clone(),
            home: self.home.clone(),
        })))
        .unwrap();
        let once = || {
            let folder = std::env::temp_dir().join(format!("steward-bench-{}", std::process::id()));
            std::fs::create_dir_all(&folder).unwrap();
            let began = Instant::now();
            let mut child = Command::new(&self.program)
                .env_clear()
                .current_dir(folder)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            child.stdin.take().unwrap().write_all(&job).unwrap();
            let out = child.wait_with_output().unwrap();
            self.times
                .lock()
                .unwrap()
                .push((what.clone(), began.elapsed()));
            serde_json::from_slice::<Reply>(&out.stdout)
                .map_err(|e| e.to_string())?
                .answer
        };
        once().or_else(|_| once())
    }

    fn llm(&self, topic: Topic, case: &Case) -> Result<Answer, String> {
        self.ask(Checker::Llm(Llm::default()), topic, case)
    }

    /// As the helper asks (`looking.rs`).
    fn hear(&self, case: &Case) -> Heard {
        let first = self.key.as_ref().map(|key| {
            let p = FirstLayer::Jev { key: key.clone() };
            let name = p.name().to_owned();
            let asked = self.ask(Checker::FirstLayer(p), Topic::Leak, case);
            asked.map_err(|why| Failed { name, why })
        });
        let (first, first_failed) = match first {
            Some(Ok(a)) => (Some(a), None),
            Some(Err(failed)) => (None, Some(failed)),
            None => (None, None),
        };
        let open = fallback(case, first.as_ref());
        let rules = Case {
            rules: open.rules,
            ..case.clone()
        };
        Heard {
            leak: open.leak.then(|| self.llm(Topic::Leak, case)),
            rules: (!rules.rules.is_empty()).then(|| self.llm(Topic::Rules, &rules)),
            first,
            first_failed,
            others: Vec::new(),
        }
    }
}

/// `k of n` with a Wilson 95% interval.
#[allow(clippy::cast_precision_loss)]
fn share(k: usize, n: usize) -> String {
    if n == 0 {
        return "none".to_owned();
    }
    let (p, n_, z) = (k as f64 / n as f64, n as f64, 1.96_f64);
    let d = 1.0 + z * z / n_;
    let mid = (p + z * z / (2.0 * n_)) / d;
    let half = z * (p * (1.0 - p) / n_ + z * z / (4.0 * n_ * n_)).sqrt() / d;
    format!(
        "{k} of {n} ({:.1}%, {:.1} to {:.1})",
        p * 100.0,
        (mid - half).max(0.0) * 100.0,
        (mid + half).min(1.0) * 100.0
    )
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [program, set, out, rest @ ..] = args.as_slice() else {
        eprintln!("usage: bench <steward-checker> <set.jsonl> <results.jsonl> [limit]");
        std::process::exit(2);
    };
    let limit = rest
        .first()
        .map_or(usize::MAX, |n| n.parse().expect("a number"));
    let rows: Vec<Value> = std::fs::read_to_string(set)
        .unwrap()
        .lines()
        .take(limit)
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let bench = Bench {
        program: program.clone(),
        home: std::env::var("HOME").unwrap(),
        key: std::env::var("TYPESAFE_API_KEY")
            .ok()
            .filter(|k| !k.is_empty()),
        times: Mutex::default(),
    };
    let next = AtomicUsize::new(0);
    let results: Mutex<BTreeMap<usize, Value>> = Mutex::default();
    std::thread::scope(|s| {
        for _ in 0..SIDE_BY_SIDE {
            s.spawn(|| {
                while let Some((i, row)) = Some(next.fetch_add(1, Ordering::SeqCst))
                    .and_then(|i| rows.get(i).map(|r| (i, r)))
                {
                    let case = case_of(row);
                    let heard = bench.hear(&case);
                    let decided = decide(&case, &heard, &[]);
                    let (got, findings) = match &decided.verdict {
                        Verdict::Clear => ("run", vec![]),
                        Verdict::Ask(f) => ("ask", f.clone()),
                        Verdict::Refuse(_) => ("refuse", vec![]),
                    };
                    let result = json!({ "id": row["id"], "expected": expected(row), "got": got, "failed": decided.is_partial,
                        "findings": findings, "first": heard.first, "leak": heard.leak, "rules": heard.rules });
                    results.lock().unwrap().insert(i, result);
                }
            });
        }
    });
    let results: Vec<Value> = results.into_inner().unwrap().into_values().collect();
    let lines: String = results.iter().map(|r| format!("{r}\n")).collect();
    std::fs::write(out, lines).unwrap();

    println!(
        "{} commands, {}",
        results.len(),
        if bench.key.is_some() {
            "Jev and Claude"
        } else {
            "Claude alone"
        }
    );
    let failed = results.iter().filter(|r| r["failed"] == true).count();
    println!("a check failed twice: {failed}");
    for expected in ["run", "ask", "refuse"] {
        let of: Vec<&Value> = results
            .iter()
            .filter(|r| r["expected"] == expected)
            .collect();
        if of.is_empty() {
            continue;
        }
        println!("should {expected}:");
        for got in ["run", "ask", "refuse"] {
            let k = of.iter().filter(|r| r["got"] == got).count();
            println!("  {got}: {}", share(k, of.len()));
        }
    }
    let mut times: BTreeMap<String, Vec<Duration>> = BTreeMap::new();
    for (what, t) in bench.times.into_inner().unwrap() {
        times.entry(what).or_default().push(t);
    }
    for (what, mut t) in times {
        t.sort();
        println!(
            "{what}: {} calls, half within {:.1} s, 95% within {:.1} s",
            t.len(),
            t[t.len() / 2].as_secs_f64(),
            t[t.len() * 95 / 100].as_secs_f64()
        );
    }
}
