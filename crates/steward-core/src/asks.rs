//! Every question there is, in the words of `docs/questions.md`. A new one is a new function here, and an entry in
//! [`examples`]: the shared tests, the guide and every place take it from there.

use crate::{
    model::{GrantKind, Level, Meta, Rule, RuleKind, Who},
    policy,
    question::{Choice, Effect, Fact, Finding, Kind, Part, Question, Tone},
    service::ALLOW_SECONDS,
};

impl Level {
    /// What a level asks of the person, in a few words.
    pub fn means(self) -> &'static str {
        match self {
            Self::Open => "commands run with no touch",
            Self::Session => "one touch, then the secret stays open for the session",
            Self::Always => "every command waits for your touch",
        }
    }
    /// As it is stored and typed in an answer.
    pub fn key(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Session => "session",
            Self::Always => "always",
        }
    }
    pub fn from_key(key: &str) -> Option<Self> {
        [Self::Open, Self::Session, Self::Always]
            .into_iter()
            .find(|l| l.key() == key)
    }
    /// A level as a label: "No prompt".
    pub fn title(self) -> String {
        let w = self.words();
        format!("{}{}", w[..1].to_uppercase(), &w[1..])
    }
}

impl RuleKind {
    fn with_article(self) -> &'static str {
        match self {
            Self::Block => "a block rule",
            Self::Ask => "an ask rule",
        }
    }
    fn effect(self) -> &'static str {
        match self {
            Self::Block => "a command that breaks it is refused",
            Self::Ask => "a command that breaks it stops for your OK",
        }
    }
}

/// The ids of what a question lets the person fill in.
pub const LEVEL: &str = "level";
pub const RULES: &str = "rules";
pub const REACH: &str = "reach";

fn blank(kind: Kind, effect: Effect, title: String, no: &str, yes: &str) -> Question {
    Question {
        kind,
        effect,
        title,
        secret: String::new(),
        level: String::new(),
        asked_by: String::new(),
        facts: Vec::new(),
        findings: Vec::new(),
        command: None,
        parts: Vec::new(),
        note: String::new(),
        lasts: false,
        no: no.to_owned(),
        yes: yes.to_owned(),
    }
}

/// Claude's requests say so in the question itself.
fn title(by: Who, text: &str) -> String {
    match by {
        Who::Person => text.to_owned(),
        Who::Agent => {
            let mut chars = text.chars();
            let first: String = chars
                .next()
                .into_iter()
                .flat_map(char::to_lowercase)
                .collect();
            format!("Claude asks: {first}{}", chars.as_str())
        }
    }
}

fn programs(list: &[String]) -> String {
    if list.is_empty() {
        "any program".to_owned()
    } else {
        format!("only with {}", list.join(", "))
    }
}

fn level_text(level: Level) -> String {
    format!("{}: {}", level.words(), level.means())
}

// ---- running ----

#[derive(Debug, Clone, Copy)]
pub struct RunFacts<'a> {
    pub secret: &'a str,
    pub level: Level,
    /// The value is open already: there is no touch that opens it, only a yes or a no.
    pub is_open: bool,
    pub program: &'a str,
    pub folder: &'a str,
    pub asked_by: &'a str,
    pub is_claude: bool,
    pub command: &'a str,
    pub findings: &'a [Finding],
    /// One line by a model.
    pub does: Option<&'a str>,
}

pub fn run(f: &RunFacts<'_>) -> Question {
    // Only a Claude Code session can keep a secret open.
    let is_session = f.is_claude && !f.is_open && f.level == Level::Session;
    let effect = if f.is_open {
        Effect::Harmless
    } else {
        Effect::Opens
    };
    let mut facts = vec![
        Fact::new("Folder", f.folder),
        Fact::new("Runs with", f.program),
    ];
    if let Some(does) = f.does {
        facts.push(Fact::new("A model says", does));
    }
    let mut parts = Vec::new();
    if f.is_claude {
        parts.push(Part::Words {
            label: "Or tell Claude what to do instead".to_owned(),
        });
    }
    Question {
        secret: f.secret.to_owned(),
        level: f.level.title(),
        // Two sessions can work in one folder; only this tells them apart.
        asked_by: if !f.is_claude || is_session {
            f.asked_by.to_owned()
        } else {
            String::new()
        },
        facts,
        findings: f.findings.to_vec(),
        command: Some(f.command.to_owned()),
        parts,
        note: if is_session {
            "Later commands ask only about a risk".to_owned()
        } else {
            "Asks again next time".to_owned()
        },
        lasts: is_session,
        ..blank(
            Kind::Run,
            effect,
            format!("Run this command with {}?", f.secret),
            "Don't run it",
            if is_session {
                "Run it and keep the secret open"
            } else {
                "Run it once"
            },
        )
    }
}

/// Lets the last refused command run one time.
pub fn run_once(meta: &Meta, command: &str, why: &str, unread: bool) -> Question {
    let mut facts = vec![
        Fact::new("Refused by", why),
        Fact::new(
            "After",
            format!(
                "exactly this command may run one time, in the next {} minutes",
                ALLOW_SECONDS / 60
            ),
        ),
    ];
    if unread {
        facts.push(Fact::new(
            "Careful",
            "a script it runs could not be read, so a change to that script would not be noticed",
        ));
    }
    Question {
        secret: meta.name.clone(),
        level: meta.level.title(),
        facts,
        command: Some(command.to_owned()),
        ..blank(
            Kind::Run,
            Effect::Weakens,
            format!("Let the refused command run once with {}?", meta.name),
            "Keep it refused",
            "Let it run once",
        )
    }
}

// ---- a new secret ----

/// `meta`: as it was asked for. `suggested`: the level Claude would choose.
pub fn new_secret(meta: &Meta, suggested: Option<Level>) -> Question {
    let level = suggested.unwrap_or(Level::Session);
    let choices = [Level::Session, Level::Always, Level::Open]
        .into_iter()
        .map(|l| {
            let mark = match suggested {
                Some(s) if s == l => " (Claude suggests)",
                _ if l == Level::Session => " (suggested)",
                _ => "",
            };
            Choice::new(l.key(), format!("{}{mark}", l.title()), l.means())
        })
        .collect();
    let mut facts = vec![Fact::new("What it is", meta.description.clone()).by(meta.by)];
    if !meta.programs.is_empty() || meta.by == Who::Agent {
        facts.push(Fact::new("Programs", programs(&meta.programs)).by(meta.by));
    }
    facts.push(Fact::new(
        "Works in",
        format!("{} and the folders below it", meta.home),
    ));
    let mut parts = vec![Part::Pick {
        id: LEVEL.to_owned(),
        label: "When should it ask for your touch?".to_owned(),
        choices,
        chosen: level.key().to_owned(),
    }];
    if !meta.rules.is_empty() {
        parts.push(Part::Ticks {
            id: RULES.to_owned(),
            label: "Rules to keep".to_owned(),
            choices: meta
                .rules
                .iter()
                .map(|r| Choice::new(r.id.to_string(), r.kind.word(), r.text.clone()))
                .collect(),
            claude: meta.by == Who::Agent,
        });
    }
    parts.push(Part::Value {
        label: "Its value".to_owned(),
    });
    Question {
        secret: meta.name.clone(),
        facts,
        parts,
        ..blank(
            Kind::New,
            Effect::Harmless,
            title(meta.by, &format!("Add the secret {}?", meta.name)),
            "Don't add it",
            "Store it",
        )
    }
}

// ---- changes ----

/// One thing a change is about.
struct Step {
    title: String,
    what: &'static str,
    facts: Vec<Fact>,
    no: &'static str,
    yes: &'static str,
}

fn steps(old: &Meta, new: &Meta, by: Who, has_value: bool) -> Vec<Step> {
    let name = &old.name;
    let mut out = Vec::new();
    if old.description != new.description {
        out.push(Step {
            title: format!("Change the description of {name}?"),
            what: "description",
            facts: vec![
                Fact::new("Now", old.description.clone()).by(old.described_by),
                Fact::new("After", new.description.clone()).by(by),
            ],
            no: "Keep the description",
            yes: "Use the new description",
        });
    }
    if has_value {
        out.push(Step {
            title: format!("Type a new value for {name}?"),
            what: "value",
            facts: vec![
                Fact::new("What it is", old.description.clone()).by(old.described_by),
                Fact::new("After", "the value stored now is gone"),
            ],
            no: "Keep the value",
            yes: "Store the new value",
        });
    }
    if old.programs != new.programs {
        let is_any = new.programs.is_empty();
        let mut facts = vec![
            Fact::new("Now", programs(&old.programs)),
            Fact::new("After", programs(&new.programs)),
        ];
        if is_any && old.level == new.level {
            facts.push(Fact::new("Level stays", level_text(old.level)));
        }
        out.push(Step {
            title: if is_any {
                format!("Let any program use {name}?")
            } else {
                format!("Allow {name} only with {}?", new.programs.join(", "))
            },
            what: "programs",
            facts,
            no: "Keep the programs as they are",
            yes: if is_any {
                "Let any program use it"
            } else {
                "Allow only the new list"
            },
        });
    }
    if old.level != new.level {
        out.push(Step {
            title: match new.level {
                Level::Open => format!("Use {name} with no prompt?"),
                Level::Session => format!("Ask once per session for {name}?"),
                Level::Always => format!("Always ask for {name}?"),
            },
            what: "level",
            facts: vec![
                Fact::new("Now", level_text(old.level)),
                Fact::new("After", level_text(new.level)),
            ],
            no: "Keep the level",
            yes: "Change the level",
        });
    }
    out.extend(rule_steps(old, new, by));
    out
}

fn rule_steps(old: &Meta, new: &Meta, by: Who) -> Vec<Step> {
    let name = &old.name;
    let in_list = |rules: &[Rule], id: u32| rules.iter().find(|r| r.id == id).cloned();
    let words = |r: &Rule| Fact::new("Rule", r.text.clone()).by(r.by);
    let removed = old
        .rules
        .iter()
        .filter(|r| in_list(&new.rules, r.id).is_none())
        .map(|r| Step {
            title: format!("Delete rule {} of {name}?", r.id),
            what: "rules",
            facts: vec![
                words(r),
                Fact::new("Now", r.kind.effect()),
                Fact::new("After", "commands are no longer checked for it"),
            ],
            no: "Keep the rule",
            yes: "Delete the rule",
        });
    let added_or_changed = new.rules.iter().filter_map(|r| {
        let Some(was) = in_list(&old.rules, r.id) else {
            return Some(Step {
                title: format!("Add {} to {name}?", r.kind.with_article()),
                what: "rules",
                facts: vec![
                    Fact::new("Rule", r.text.clone()).by(by),
                    Fact::new("After", r.kind.effect()),
                ],
                no: "Don't add the rule",
                yes: "Add the rule",
            });
        };
        (was != *r).then(|| Step {
            title: format!("Make rule {} of {name} {}?", r.id, r.kind.with_article()),
            what: "rules",
            facts: vec![
                words(r),
                Fact::new("Now", was.kind.effect()),
                Fact::new("After", r.kind.effect()),
            ],
            no: match was.kind {
                RuleKind::Block => "Keep it a block rule",
                RuleKind::Ask => "Keep it an ask rule",
            },
            yes: match r.kind {
                RuleKind::Block => "Make it a block rule",
                RuleKind::Ask => "Make it an ask rule",
            },
        })
    });
    removed.chain(added_or_changed).collect()
}

/// A change of one secret. The question is about what is different and nothing else (D75). `has_value`: a new value is
/// typed with it. `None`: nothing is different.
pub fn change(old: &Meta, new: &Meta, by: Who, has_value: bool) -> Option<Question> {
    let mut steps = steps(old, new, by, has_value);
    let effect = if has_value && old.level != Level::Open {
        Effect::Final
    } else if policy::is_looser(old, new) {
        Effect::Weakens
    } else {
        Effect::Harmless
    };
    let (text, facts, no, yes) = match steps.len() {
        0 => return None,
        1 => {
            let s = steps.remove(0);
            (s.title, s.facts, s.no, s.yes)
        }
        _ => {
            // Claude can ask for several at once: each has its own lines.
            let mut what: Vec<&str> = steps.iter().map(|s| s.what).collect();
            what.dedup();
            let facts = steps
                .iter()
                .flat_map(|s| {
                    s.facts.iter().map(|f| Fact {
                        label: format!("{}, {}", f.label, s.what),
                        ..f.clone()
                    })
                })
                .collect();
            (
                format!("Change the {} of {}?", what.join(", the "), old.name),
                facts,
                "Keep all of it as it is",
                "Make all these changes",
            )
        }
    };
    Some(Question {
        secret: old.name.clone(),
        level: old.level.title(),
        facts,
        parts: if has_value {
            vec![Part::Value {
                label: "The new value".to_owned(),
            }]
        } else {
            Vec::new()
        },
        ..blank(Kind::Change, effect, title(by, &text), no, yes)
    })
}

pub fn remove(meta: &Meta, by: Who) -> Question {
    let after = match meta.rules.len() {
        0 => "the value cannot be recovered".to_owned(),
        1 => "the value cannot be recovered, and its rule goes with it".to_owned(),
        n => format!("the value cannot be recovered, and its {n} rules go with it"),
    };
    Question {
        secret: meta.name.clone(),
        level: meta.level.title(),
        facts: vec![
            Fact::new("What it is", meta.description.clone()).by(meta.described_by),
            Fact::new("After", after),
        ],
        ..blank(
            Kind::Change,
            Effect::Final,
            title(by, &format!("Delete {} and its value?", meta.name)),
            "Keep the secret",
            "Delete the secret and its value",
        )
    }
}

/// `now` and `after`: the locks. One is added or taken away (D52).
pub fn set_lock(meta: &Meta, lock: &str, now: &[String], after: &[String]) -> Question {
    let (text, no, yes) = if after.len() > now.len() {
        (
            format!("Add the lock {lock} to {}?", meta.name),
            "Keep the locks as they are",
            "Add the lock",
        )
    } else {
        (
            format!("Remove the lock {lock} from {}?", meta.name),
            "Keep the lock",
            "Remove the lock",
        )
    };
    Question {
        secret: meta.name.clone(),
        level: meta.level.title(),
        facts: vec![
            Fact::new("Now", format!("opens with {}", now.join(" or "))),
            Fact::new("After", format!("opens with {}", after.join(" or "))),
        ],
        ..blank(Kind::Change, Effect::Weakens, text, no, yes)
    }
}

// ---- folders ----

/// `repo`: the main folder of the repository, when the folder is a worktree of one. `only`: the reach the person named.
pub fn allow(
    meta: &Meta,
    by: Who,
    folder: &str,
    repo: Option<&str>,
    only: Option<GrantKind>,
) -> Question {
    let mut choices = Vec::new();
    if only != Some(GrantKind::Repo) || repo.is_none() {
        choices.push(Choice::new("path", "Only this folder", folder));
    }
    if let Some(repo) = repo.filter(|_| only != Some(GrantKind::Path)) {
        choices.push(Choice::new("repo", "All worktrees of this repo", repo));
    }
    let chosen = choices.first().map(|c| c.value.clone()).unwrap_or_default();
    Question {
        secret: meta.name.clone(),
        level: meta.level.title(),
        facts: vec![
            Fact::new("What it is", meta.description.clone()).by(meta.described_by),
            Fact::new("Added in", meta.home.clone()),
        ],
        parts: vec![Part::Pick {
            id: REACH.to_owned(),
            label: "Where".to_owned(),
            choices,
            chosen,
        }],
        ..blank(
            Kind::Allow,
            Effect::Weakens,
            title(by, &format!("Allow {} here?", meta.name)),
            "Don't allow it",
            "Allow it",
        )
    }
}

/// `places`: where it stops working.
pub fn stop_allowing(meta: &Meta, by: Who, places: &[String]) -> Question {
    Question {
        secret: meta.name.clone(),
        level: meta.level.title(),
        facts: places
            .iter()
            .map(|p| Fact::new("Now", format!("Claude can use it in {p}")))
            .chain([Fact::new("After", "Claude can no longer use it there")])
            .collect(),
        ..blank(
            Kind::Change,
            Effect::Harmless,
            title(by, &format!("Stop allowing {} here?", meta.name)),
            "Keep it allowed",
            "Stop allowing it here",
        )
    }
}

// ---- checkers and the log ----

pub fn trust_checker(name: &str, path: &str) -> Question {
    Question {
        facts: vec![
            Fact::new("Program", path),
            Fact::new(
                "Sees",
                "every command that uses a secret, its scripts and the rules. Open values are hidden first",
            ),
            Fact::new(
                "After",
                "it can also clear a command, so that nobody asks you",
            ),
            Fact::new("Until", "its file changes"),
        ],
        ..blank(
            Kind::Other,
            Effect::Weakens,
            format!("Trust the checker {name}?"),
            "Let it only stop commands",
            "Trust it",
        )
    }
}

pub fn add_checker(name: &str, path: &str) -> Question {
    Question {
        facts: vec![
            Fact::new("Program", path),
            Fact::new(
                "Sees",
                "every command that uses a secret, its scripts and the rules. Open values are hidden first",
            ),
            Fact::new(
                "After",
                "it can make the window ask you. It cannot clear a command until you trust it",
            ),
        ],
        ..blank(
            Kind::Other,
            Effect::Weakens,
            format!("Add the checker {name}?"),
            "Don't add it",
            "Add the checker",
        )
    }
}

// ---- the page ----

/// A passkey that may pair the page's tabs (D149, D151). `made`: when the browser made it, in words. `code`: random, for
/// the person to type into the page (D154): a program that offers a key of its own at the same moment cannot know it.
pub fn add_page_passkey(made: &str, code: &str, count: usize) -> Question {
    Question {
        note: "Type the code into the page you opened with /secret page and add it here, in either order, within a minute"
            .to_owned(),
        facts: vec![
            Fact::new("Type on the page", code),
            Fact::new("Made", made),
            Fact::new(
                "After",
                "a page tab paired with this passkey may answer questions a click can answer, also from your phone",
            ),
            Fact::new(
                "Now",
                match count {
                    0 => "no passkey may pair the page".to_owned(),
                    1 => "1 passkey may pair the page".to_owned(),
                    n => format!("{n} passkeys may pair the page"),
                },
            ),
        ],
        ..blank(
            Kind::Other,
            Effect::Weakens,
            "Let a passkey answer questions on the page?".to_owned(),
            "Don't add it",
            "Add the passkey",
        )
    }
}

pub fn remove_page_passkeys(count: usize) -> Question {
    Question {
        facts: vec![
            Fact::new("Now", format!("{count} passkey(s) may pair the page")),
            Fact::new(
                "After",
                "no tab can be paired until a passkey is added again",
            ),
        ],
        ..blank(
            Kind::Other,
            Effect::Harmless,
            "Remove the page's passkeys?".to_owned(),
            "Keep them",
            "Remove them",
        )
    }
}

/// Where questions are asked first (D148). The page is a new way to answer, so it takes a touch; back to the Mac window
/// a click is enough.
pub fn choose_place(to_page: bool) -> Question {
    let (title, now, after, no, yes, effect) = if to_page {
        (
            "Ask on the page first?",
            "questions are asked in this Mac's window",
            "questions a click can answer are asked on the page, in a tab paired with a passkey. The rest stay here",
            "Keep asking here",
            "Ask on the page",
            Effect::Weakens,
        )
    } else {
        (
            "Ask in the Mac window again?",
            "questions a click can answer are asked on the page",
            "every question is asked in this Mac's window",
            "Keep the page",
            "Ask here",
            Effect::Harmless,
        )
    };
    Question {
        facts: vec![Fact::new("Now", now), Fact::new("After", after)],
        ..blank(Kind::Other, effect, title.to_owned(), no, yes)
    }
}

pub fn remove_checker(name: &str) -> Question {
    Question {
        facts: vec![
            Fact::new("Now", "it checks every command that uses a secret"),
            Fact::new("After", "commands are no longer checked by it"),
        ],
        ..blank(
            Kind::Other,
            Effect::Weakens,
            format!("Remove the checker {name}?"),
            "Keep the checker",
            "Remove the checker",
        )
    }
}

/// Jev's key. With one, Jev can settle clear cases and sees commands and scripts.
pub fn jev_key(has_one: bool) -> Question {
    let mut after = "Jev, a service of TypeSafe, sees every command that uses a secret and its scripts, and settles the clearest ones".to_owned();
    if has_one {
        after = format!("this key replaces the stored one. {after}");
    }
    Question {
        facts: vec![
            Fact::new(
                "Now",
                if has_one {
                    "a key is stored"
                } else {
                    "no key: Claude checks alone"
                },
            ),
            Fact::new("After", after),
        ],
        parts: vec![Part::Value {
            label: "The key".to_owned(),
        }],
        ..blank(
            Kind::Other,
            Effect::Weakens,
            "Use Jev with this key?".to_owned(),
            "Keep it as it is",
            "Use this key",
        )
    }
}

pub fn read_log(count: usize) -> Question {
    Question {
        facts: vec![Fact::new(
            "Shows",
            format!("the last {count} commands that used a secret, in your terminal"),
        )],
        ..blank(
            Kind::Other,
            Effect::Opens,
            "Show the log of commands?".to_owned(),
            "Don't show it",
            "Show it",
        )
    }
}

// ---- one of each ----

fn example_meta(level: Level) -> Meta {
    Meta {
        name: "DB_URL_a1b2c3".into(),
        base: "DB_URL".into(),
        description: "a fake one".into(),
        home: "/work/repo".into(),
        created_at: 0,
        by: Who::Agent,
        described_by: Who::Agent,
        level,
        rules: vec![
            Rule {
                id: 1,
                kind: RuleKind::Block,
                text: "No writes.".into(),
                by: Who::Agent,
                at: 0,
            },
            Rule {
                id: 2,
                kind: RuleKind::Ask,
                text: "Reads of calls need my OK.".into(),
                by: Who::Person,
                at: 0,
            },
        ],
        programs: vec!["psql".into()],
    }
}

/// One of every question, with its name, for the shared tests and the guide. A question that is not here is not tested.
pub fn examples() -> Vec<(&'static str, Question)> {
    let m = example_meta(Level::Always);
    let edited = |edit: fn(&mut Meta)| {
        let mut new = m.clone();
        edit(&mut new);
        new
    };
    let findings = [Finding {
        tone: Tone::Bad,
        label: "May break".into(),
        text: "rule 1 (block): No writes.".into(),
    }];
    let facts = |level, is_open| RunFacts {
        secret: "DB_URL_a1b2c3",
        level,
        is_open,
        program: "/bin/zsh",
        folder: "/work/repo",
        asked_by: "Claude Code session 7",
        is_claude: true,
        command: "psql \"$DB_URL_a1b2c3\" -c 'select 1'",
        findings: &findings,
        does: Some("Reads one number."),
    };
    let (one, both) = (["mac".to_owned()], ["mac".to_owned(), "passkey".to_owned()]);
    let outside = |level| RunFacts {
        asked_by: "a program outside Claude Code",
        is_claude: false,
        ..facts(level, false)
    };
    let mut out = vec![
        ("run, always ask", run(&facts(Level::Always, false))),
        ("run, once per session", run(&facts(Level::Session, false))),
        (
            "run, risky with an open secret",
            run(&facts(Level::Session, true)),
        ),
        (
            "run, once per session, outside Claude",
            run(&outside(Level::Session)),
        ),
        (
            "run, always ask, outside Claude",
            run(&outside(Level::Always)),
        ),
        ("run once", run_once(&m, "psql -f x", "rule 1", true)),
        ("new secret", new_secret(&m, Some(Level::Always))),
        (
            "new secret, by the person",
            new_secret(
                &Meta {
                    by: Who::Person,
                    rules: vec![],
                    programs: vec![],
                    ..m.clone()
                },
                None,
            ),
        ),
        ("remove", remove(&m, Who::Agent)),
        ("add a lock", set_lock(&m, "passkey", &one, &both)),
        ("remove a lock", set_lock(&m, "passkey", &both, &one)),
        (
            "allow",
            allow(&m, Who::Agent, "/work/wt", Some("/work/main"), None),
        ),
        (
            "stop allowing",
            stop_allowing(&m, Who::Person, &["/work/wt".to_owned()]),
        ),
        ("add a checker", add_checker("mine", "/opt/mine")),
        ("trust a checker", trust_checker("mine", "/opt/mine")),
        ("remove a checker", remove_checker("mine")),
        ("jev key", jev_key(false)),
        ("another jev key", jev_key(true)),
        ("read the log", read_log(200)),
        (
            "add a page passkey",
            add_page_passkey("today at 14:02, in Safari on this Mac", "3F9A-07C2", 0),
        ),
        ("remove the page passkeys", remove_page_passkeys(2)),
        ("ask on the page", choose_place(true)),
        ("ask in the Mac window", choose_place(false)),
    ];
    let changes: [(&str, Meta, bool); 11] = [
        (
            "describe",
            edited(|m| m.description = "another".into()),
            false,
        ),
        ("value", m.clone(), true),
        ("any program", edited(|m| m.programs.clear()), false),
        (
            "other programs",
            edited(|m| m.programs = vec!["curl".into()]),
            false,
        ),
        ("weaker level", edited(|m| m.level = Level::Open), false),
        ("delete a rule", edited(|m| drop(m.rules.remove(0))), false),
        (
            "ask instead of block",
            edited(|m| m.rules[0].kind = RuleKind::Ask),
            false,
        ),
        (
            "block instead of ask",
            edited(|m| m.rules[1].kind = RuleKind::Block),
            false,
        ),
        (
            "add an ask rule",
            edited(|m| {
                m.rules.push(Rule {
                    id: 3,
                    kind: RuleKind::Ask,
                    text: "x".into(),
                    by: Who::Agent,
                    at: 0,
                });
            }),
            false,
        ),
        (
            "add a block rule",
            edited(|m| {
                m.rules.push(Rule {
                    id: 3,
                    kind: RuleKind::Block,
                    text: "x".into(),
                    by: Who::Agent,
                    at: 0,
                });
            }),
            false,
        ),
        (
            "several at once",
            edited(|m| {
                m.description = "another".into();
                m.programs.clear();
            }),
            true,
        ),
    ];
    out.extend(changes.into_iter().filter_map(|(name, new, has_value)| {
        change(&m, &new, Who::Agent, has_value).map(|q| (name, q))
    }));
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::question::Needs;

    pub(crate) fn run_facts(command: &str) -> RunFacts<'_> {
        RunFacts {
            secret: "DB_URL_a1b2c3",
            level: Level::Always,
            is_open: false,
            program: "/bin/zsh",
            folder: "/work/repo",
            asked_by: "Claude Code session 7",
            is_claude: true,
            command,
            findings: &[],
            does: None,
        }
    }

    fn by_name(name: &str) -> Question {
        examples()
            .into_iter()
            .find(|(n, _)| *n == name)
            .unwrap_or_else(|| panic!("no example {name}"))
            .1
    }

    #[test]
    fn what_a_yes_does_decides_what_it_needs() {
        let clicks = [
            "run, risky with an open secret",
            "new secret",
            "new secret, by the person",
            "stop allowing",
            "describe",
            "block instead of ask",
            "add an ask rule",
            "add a block rule",
            "remove the page passkeys",
            "ask in the Mac window",
        ];
        for (name, q) in examples() {
            let wanted = if clicks.contains(&name) {
                Needs::Click
            } else {
                Needs::Touch
            };
            assert_eq!(q.needs(), wanted, "{name}");
        }
    }

    #[test]
    fn a_question_is_one_line_and_its_options_say_what_they_do() {
        for (name, q) in examples() {
            assert!(
                q.title.ends_with('?') && !q.title.contains('\n'),
                "{name}: {}",
                q.title
            );
            assert_ne!(q.no, q.yes, "{name}");
            for label in [&q.no, &q.yes] {
                let l = label.to_lowercase();
                assert!(
                    !["yes", "no", "ok", "cancel", "change it"].contains(&l.as_str()),
                    "{name}: {label}"
                );
            }
        }
    }

    #[test]
    fn one_change_is_asked_with_now_and_after_and_nothing_else() {
        let q = by_name("any program");
        assert_eq!(q.title, "Claude asks: let any program use DB_URL_a1b2c3?");
        let facts: Vec<_> = q
            .facts
            .iter()
            .map(|f| (f.label.as_str(), f.text.as_str()))
            .collect();
        assert_eq!(
            facts,
            [
                ("Now", "only with psql"),
                ("After", "any program"),
                (
                    "Level stays",
                    "always ask: every command waits for your touch"
                ),
            ]
        );
        assert!(q.parts.is_empty(), "no second change rides along");
        let m = example_meta(Level::Open);
        assert!(change(&m, &m, Who::Person, false).is_none());
    }

    #[test]
    fn several_changes_say_which_line_is_about_what() {
        let q = by_name("several at once");
        assert_eq!(
            q.title,
            "Claude asks: change the description, the value, the programs of DB_URL_a1b2c3?"
        );
        assert!(
            q.facts
                .iter()
                .any(|f| f.label == "After, programs" && f.text == "any program")
        );
        assert_eq!(q.needs(), Needs::Touch);
    }

    /// `docs/questions.md`: the first line names the secret and what will happen, and a change says what is so now.
    #[test]
    fn a_change_names_its_secret_and_says_what_is_so_now() {
        assert!(by_name("run once").title.contains("DB_URL_a1b2c3"));
        assert_eq!(
            by_name("weaker level").title,
            "Claude asks: use DB_URL_a1b2c3 with no prompt?"
        );
        for name in [
            "add a lock",
            "remove a lock",
            "stop allowing",
            "remove a checker",
            "jev key",
        ] {
            let labels: Vec<_> = by_name(name).facts.into_iter().map(|f| f.label).collect();
            for wanted in ["Now", "After"] {
                assert!(labels.iter().any(|l| l == wanted), "{name}: {labels:?}");
            }
        }
        let after = |has_one| jev_key(has_one).facts[1].text.clone();
        assert!(after(true).contains("replaces the stored one"));
        assert!(!after(false).contains("stored"));
    }

    #[test]
    fn claudes_words_are_marked() {
        for name in [
            "new secret",
            "remove",
            "describe",
            "add an ask rule",
            "delete a rule",
        ] {
            assert!(by_name(name).facts.iter().any(|f| f.claude), "{name}");
        }
        assert!(
            by_name("new secret, by the person")
                .facts
                .iter()
                .all(|f| !f.claude)
        );
    }

    #[test]
    fn allowing_names_every_place_a_yes_reaches() {
        let m = example_meta(Level::Always);
        let reach = |repo, only| match &allow(&m, Who::Person, "/wt", repo, only).parts[0] {
            Part::Pick { choices, .. } => {
                choices.iter().map(|c| c.note.clone()).collect::<Vec<_>>()
            }
            _ => vec![],
        };
        assert_eq!(reach(Some("/main"), None), ["/wt", "/main"]);
        assert_eq!(reach(Some("/main"), Some(GrantKind::Repo)), ["/main"]);
        assert_eq!(reach(Some("/main"), Some(GrantKind::Path)), ["/wt"]);
        assert_eq!(reach(None, Some(GrantKind::Repo)), ["/wt"]);
    }
}
