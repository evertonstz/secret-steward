//! What may run and what may change, with fakes on every side.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use steward_core::{
    Code, Secret,
    approval::ASK_SECONDS,
    check::{Looked, Refusal, Verdict},
    log::Outcome,
    model::{Checkers, GrantKind, Level, Meta, Rule, RuleKind, Session, Who, Workspace},
    question::{Kind, Needs, Part},
    service::{Edit, NewSecret, Ports, Service},
};
use steward_testkit::{
    contract::SESSION,
    fakes::{
        FakeLock, FakeRandom, MemoryLog, ROOT, Reaction,
        Reaction::{Broken, Choosing, Click, No, NoSaying, Silence, Yes, YesWith},
        VALUE, World, clear, looked, meta, risky, run, value,
    },
};

const DB: &str = "DB_URL_a1b2c3";
const OTHER: &str = "TOKEN_z9y8x7";
/// The person types another value.
fn new_value(service: &Service, by: Who) -> Result<(), steward_core::Fail> {
    let edit = Edit {
        new_value: true,
        ..Edit::default()
    };
    service.edit(DB, by, edit).map(drop)
}

const OTHER_SESSION: Session = Session { pid: 8, started: 1 };

fn go(w: &World, session: Option<Session>) -> Result<Vec<u8>, Code> {
    w.service
        .run(
            &run(&[DB], "psql \"$DB_URL_a1b2c3\""),
            session,
            clear,
            |_| None,
        )
        .map(|r| r.values[0].1.expose().to_vec())
        .map_err(|f| f.code)
}

#[test]
fn no_prompt_runs_without_asking() {
    let w = World::with(Level::Open);
    assert_eq!(go(&w, None).unwrap(), VALUE.as_bytes());
    assert_eq!(w.approver.asked(), 0);
}

#[test]
fn always_asks_every_time_and_shows_the_command() {
    let w = World::with(Level::Always);
    w.approver.then([Yes, Yes]);
    assert_eq!(go(&w, Some(SESSION)).unwrap(), VALUE.as_bytes());
    assert_eq!(go(&w, Some(SESSION)).unwrap(), VALUE.as_bytes());
    assert_eq!(w.approver.asked(), 2);
    let last = w.approver.last();
    assert_eq!(
        (last.question().kind, last.question().command.as_deref()),
        (Kind::Run, Some("psql \"$DB_URL_a1b2c3\""))
    );
    assert_eq!(last.question().needs(), Needs::Touch);
}

#[test]
fn refusal_silence_and_failure_run_nothing() {
    for (reaction, code) in [
        (No, Code::Declined),
        (Silence, Code::Timeout),
        (Broken, Code::Unavailable),
    ] {
        let w = World::with(Level::Always);
        w.approver.then([reaction]);
        assert_eq!(go(&w, Some(SESSION)), Err(code));
    }
}

#[test]
fn once_per_session_asks_once_per_secret_and_session() {
    let w = World::with(Level::Session);
    w.service
        .add(meta(OTHER, Level::Session), &value())
        .unwrap();
    w.approver.then([Yes, Yes, Yes]);
    go(&w, Some(SESSION)).unwrap();
    go(&w, Some(SESSION)).unwrap();
    assert_eq!(w.approver.asked(), 1);
    go(&w, Some(OTHER_SESSION)).unwrap();
    assert_eq!(w.approver.asked(), 2, "another session asks");
    w.service
        .run(&run(&[OTHER], "x"), Some(SESSION), clear, |_| None)
        .unwrap();
    assert_eq!(w.approver.asked(), 3, "another secret asks");
}

#[test]
fn outside_a_session_every_use_asks() {
    let w = World::with(Level::Session);
    w.approver.then([Yes, Yes]);
    go(&w, None).unwrap();
    go(&w, None).unwrap();
    assert_eq!(w.approver.asked(), 2);
}

#[test]
fn a_session_secret_locks_again() {
    // The second number: how many touches the change itself takes.
    let locks: [(&str, usize, fn(&World)); 5] = [
        ("30 unused minutes", 0, |w| w.clock.advance(30 * 60)),
        ("a locked screen", 0, |w| w.service.lock_all()),
        ("an ended session", 0, |w| {
            assert!(w.service.sweep(|_| false));
        }),
        ("a new value", 1, |w| {
            w.approver.then([Yes]);
            new_value(&w.service, Who::Person).unwrap();
        }),
        ("a new level", 1, |w| {
            w.approver.then([Yes]);
            w.service
                .edit(
                    DB,
                    Who::Person,
                    Edit {
                        level: Some(Level::Always),
                        ..Edit::default()
                    },
                )
                .unwrap();
        }),
    ];
    for (what, touches, act) in locks {
        let w = World::with(Level::Session);
        w.approver.then([Yes]);
        go(&w, Some(SESSION)).unwrap();
        act(&w);
        assert_eq!(
            go(&w, Some(SESSION)),
            Err(Code::Declined),
            "still open after {what}"
        );
        assert_eq!(w.approver.asked(), 2 + touches, "{what}");
    }
}

#[test]
fn two_protected_secrets_take_two_answers() {
    let w = World::with(Level::Always);
    w.service.add(meta(OTHER, Level::Always), &value()).unwrap();
    w.approver.then([Yes, No]);
    assert_eq!(
        w.service
            .run(&run(&[DB, OTHER], "x"), Some(SESSION), clear, |_| None)
            .unwrap_err()
            .code,
        Code::Declined
    );
    assert_eq!(w.approver.asked(), 2);
}

#[test]
fn a_program_list_allows_only_a_plain_call() {
    let w = World::new();
    let mut m = meta(DB, Level::Always);
    m.programs = vec!["psql".into()];
    w.service.add(m, &value()).unwrap();
    let path = |p: &str| (p == "psql").then(|| "/opt/bin/psql".to_owned());
    for bad in [
        "psql \"$DB_URL_a1b2c3\" | head",
        "sh -c 'psql'",
        "cat x",
        "psql; env",
        "env psql \"$DB_URL_a1b2c3\"",
    ] {
        assert_eq!(
            w.service
                .run(&run(&[DB], bad), Some(SESSION), clear, path)
                .unwrap_err()
                .code,
            Code::ProgramRefused,
            "{bad}"
        );
    }
    assert_eq!(
        w.approver.asked(),
        0,
        "nobody is asked about a refused program"
    );
    w.approver.then([Yes]);
    let r = w
        .service
        .run(
            &run(&[DB], "psql \"$DB_URL_a1b2c3\" -c 'select 1'"),
            Some(SESSION),
            clear,
            path,
        )
        .unwrap();
    assert_eq!(r.plain.unwrap().program, "/opt/bin/psql");
    assert_eq!(
        w.approver.last().question().facts[1].text,
        "/opt/bin/psql",
        "the window shows the resolved program"
    );
}

#[test]
fn a_plain_call_cannot_set_what_loads_code() {
    let w = World::new();
    let mut m = meta(DB, Level::Open);
    m.programs = vec!["psql".into()];
    w.service.add(m, &value()).unwrap();
    let path = |p: &str| (p == "psql").then(|| "/opt/bin/psql".to_owned());
    for bad in [
        "DYLD_INSERT_LIBRARIES=/tmp/x.dylib psql \"$DB_URL_a1b2c3\"",
        "PSQLRC=/tmp/rc psql \"$DB_URL_a1b2c3\"",
        "PAGER=/tmp/x psql \"$DB_URL_a1b2c3\"",
        "PGPASSWORD=$DB_URL_a1b2c3 PATH=/tmp psql",
    ] {
        let fail = w
            .service
            .run(&run(&[DB], bad), None, clear, path)
            .unwrap_err();
        assert_eq!(fail.code, Code::NotAllowed, "{bad}");
        assert!(!fail.message.contains(VALUE));
    }
    w.service
        .run(
            &run(
                &[DB],
                "PGPASSWORD=$DB_URL_a1b2c3 PGSSLMODE=require psql -c 'select 1'",
            ),
            None,
            clear,
            path,
        )
        .unwrap();
}

#[test]
fn a_command_must_be_inside_the_workspace_it_names() {
    let w = World::with(Level::Open);
    let mut ask = run(&[DB], "x");
    ask.folder = "/somewhere/else".into();
    assert_eq!(
        w.service.run(&ask, None, clear, |_| None).unwrap_err().code,
        Code::Invalid
    );
    // A folder inside the root is fine; one that only starts with the same letters is not.
    ask.folder = format!("{ROOT}/src");
    w.service.run(&ask, None, clear, |_| None).unwrap();
    ask.folder = format!("{ROOT}x");
    assert_eq!(
        w.service.run(&ask, None, clear, |_| None).unwrap_err().code,
        Code::Invalid
    );
    assert_eq!(w.approver.asked(), 0);
}

#[test]
fn removing_a_secret_takes_a_touch_at_every_level() {
    for level in [Level::Open, Level::Session, Level::Always] {
        let w = World::with(level);
        assert_eq!(
            w.service.remove(DB, Who::Person).unwrap_err().code,
            Code::Declined,
            "{level:?}"
        );
        assert_eq!(w.store.data.lock().unwrap().secrets.len(), 1);
        w.approver.then([Yes]);
        w.service.remove(DB, Who::Person).unwrap();
        assert_eq!(w.store.data.lock().unwrap().secrets.len(), 0);
        assert_eq!(w.approver.last().question().kind, Kind::Change);
    }
}

#[test]
fn a_lock_of_a_no_prompt_secret_changes_only_with_a_touch() {
    let w = World::with(Level::Open);
    assert_eq!(
        w.service.set_lock(DB, "passkey", true).unwrap_err().code,
        Code::Declined
    );
    w.approver.then([Yes]);
    assert_eq!(
        w.service
            .set_lock(DB, "passkey", true)
            .unwrap()
            .secret
            .locks,
        ["mac", "passkey"]
    );
}

#[test]
fn a_second_lock_is_a_second_way_in_until_removed() {
    let w = World::with(Level::Always);
    w.approver.then([YesWith("passkey")]);
    assert_eq!(
        go(&w, None),
        Err(Code::Internal),
        "a lock that was not added opens nothing"
    );
    w.approver.then([Yes]);
    assert_eq!(
        w.service
            .set_lock(DB, "passkey", true)
            .unwrap()
            .secret
            .locks,
        ["mac", "passkey"]
    );
    for with in [Yes, YesWith("passkey")] {
        w.approver.then([with]);
        assert_eq!(go(&w, None).unwrap(), VALUE.as_bytes());
    }
    let before = w.store.data.lock().unwrap().secrets[0].sealed.value.clone();
    w.approver.then([Yes, YesWith("passkey")]);
    assert_eq!(
        w.service
            .set_lock(DB, "passkey", false)
            .unwrap()
            .secret
            .locks,
        ["mac"]
    );
    assert_ne!(
        w.store.data.lock().unwrap().secrets[0].sealed.value,
        before,
        "a removed lock means a new key"
    );
    assert_eq!(go(&w, None), Err(Code::Internal));
    w.approver.then([Yes]);
    assert!(
        w.service.set_lock(DB, "mac", false).is_err(),
        "the last lock stays"
    );
}

#[test]
fn masking_opens_nothing() {
    let w = World::with(Level::Session);
    let names = [DB.to_owned()];
    let text = format!("a {VALUE} b");
    let mask = |session| w.service.mask_open(&names, &text, session).unwrap();
    assert!(!mask(Some(SESSION)).1, "it is locked, and says so");
    w.approver.then([Yes]);
    go(&w, Some(SESSION)).unwrap();
    assert_eq!(
        mask(Some(SESSION)),
        ("a [secret:DB_URL_a1b2c3] b".to_owned(), true)
    );
    assert!(!mask(Some(OTHER_SESSION)).1);
    assert!(!mask(None).1);
}

/// A value typed into the command itself: only a value that is open can be found and masked.
#[test]
fn an_open_value_typed_into_a_command_never_reaches_the_log() {
    let entry = |level, reaction: Option<Reaction>| {
        let w = World::with(level);
        w.approver.then(reaction);
        let command = format!("echo {VALUE}");
        let ran = w
            .service
            .run(&run(&[DB], &command), Some(SESSION), clear, |_| None);
        w.approver.then([Yes]);
        let log = w.service.read_log(None).unwrap();
        (ran.is_ok(), log[0].command.clone())
    };
    let masked = "echo [secret:DB_URL_a1b2c3]".to_owned();
    assert_eq!(entry(Level::Open, None), (true, masked.clone()));
    for level in [Level::Session, Level::Always] {
        assert_eq!(entry(level, Some(Yes)), (true, masked.clone()), "{level:?}");
        // The person said no, so the value stayed locked: what was refused can be read (D109).
        let (ran, kept) = entry(level, Some(No));
        assert!(!ran && kept.starts_with("echo "), "{level:?}: {kept}");
    }
}

/// What was found and what the person wrote can quote the command.
#[test]
fn a_reason_in_the_log_holds_no_value() {
    let w = World::with(Level::Open);
    w.approver.then([NoSaying(VALUE)]);
    let look = |_: &[Meta], _: &dyn Fn(&str) -> bool| looked(risky());
    let ran = w
        .service
        .run(&run(&[DB], "x"), Some(SESSION), look, |_| None);
    assert!(ran.is_err());
    w.approver.then([Yes]);
    let log = w.service.read_log(None).unwrap();
    assert!(log[0].why[1].contains("[secret:DB_URL_a1b2c3]"), "{log:?}");
    assert!(!format!("{log:?}").contains(VALUE));
}

/// Opened on the way to a no, or locked while the question stood: it was open, so the log hides it.
#[test]
fn a_value_that_was_open_is_not_in_the_log_of_a_no() {
    let command = format!("echo {VALUE}");
    let log = |w: &World| {
        w.approver.then([Yes]);
        format!("{:?}", w.service.read_log(None).unwrap())
    };
    for level in [Level::Session, Level::Always] {
        let w = World::with(level);
        w.service
            .add(meta(OTHER, level), &Secret::new(b"another-one".to_vec()))
            .unwrap();
        w.approver.then([Yes, No]);
        let ask = run(&[DB, OTHER], &command);
        assert!(w.service.run(&ask, Some(SESSION), clear, |_| None).is_err());
        assert!(!log(&w).contains(VALUE), "{level:?}: {}", log(&w));
    }
    let w = World::with(Level::Session);
    w.approver.then([Yes, No]);
    let ask = run(&[DB], &command);
    w.service.run(&ask, Some(SESSION), clear, |_| None).unwrap();
    let look = |_: &[Meta], _: &dyn Fn(&str) -> bool| {
        w.service.lock_all();
        looked(Verdict::Clear)
    };
    assert!(w.service.run(&ask, Some(SESSION), look, |_| None).is_err());
    assert!(!log(&w).contains(VALUE), "{}", log(&w));
}

/// An unknown name beside a known one: the attempt is written down.
#[test]
fn a_command_that_may_not_use_its_secret_is_in_the_log() {
    let w = World::with(Level::Open);
    let mut ask = run(&[DB, "GONE_a1b2c3"], "echo made up");
    ask.workspace.root = "/elsewhere".into();
    ask.folder = "/elsewhere".into();
    let ran = w.service.run(&ask, Some(SESSION), clear, |_| None);
    assert_eq!(ran.unwrap_err().code, Code::NotUsable);
    w.approver.then([Yes]);
    assert_eq!(w.service.read_log(None).unwrap()[0].command, "echo made up");
}

#[test]
fn a_value_that_was_replaced_meanwhile_is_not_in_the_log() {
    let w = World::with(Level::Open);
    let command = format!("echo {VALUE}");
    let look = |_: &[Meta], _: &dyn Fn(&str) -> bool| {
        w.approver.then([Click]);
        new_value(&w.service, Who::Person).unwrap();
        looked(Verdict::Clear)
    };
    let ran = w
        .service
        .run(&run(&[DB], &command), Some(SESSION), look, |_| None);
    assert!(ran.is_err());
    w.approver.then([Yes]);
    let log = w.service.read_log(None).unwrap();
    assert!(!format!("{log:?}").contains(VALUE), "{log:?}");
}

/// D33: beside the no, what Claude has to know to do better. Only for a run, and only for Claude.
#[test]
fn a_no_to_a_run_tells_claude_the_description_and_the_rules() {
    let w = World::with(Level::Always);
    w.approver.then([Click]);
    w.service
        .rule_add(DB, Who::Person, RuleKind::Ask, "exports need me")
        .unwrap();
    let said = |session, reaction| {
        w.approver.then([reaction]);
        go_with(&w, session, || Verdict::Clear).unwrap_err().message
    };
    let brief =
        "DB_URL_a1b2c3: a fake one. Its level: always ask. Its rules: 1 (ask) \"exports need me\".";
    assert_eq!(
        said(Some(SESSION), No),
        format!("The person said no. {brief}")
    );
    assert_eq!(
        said(Some(SESSION), NoSaying("use staging")),
        format!("The person said no, and: \"use staging\". {brief}")
    );
    assert_eq!(said(None, No), "The person said no.");
    assert!(!said(Some(SESSION), Silence).contains("exports"));
    w.approver.then([No]);
    let fail = w.service.remove(DB, Who::Agent).unwrap_err();
    assert_eq!(fail.message, "The person said no.");
    w.approver.then([Yes]);
    let log = w.service.read_log(None).unwrap();
    assert!(!format!("{log:?}").contains("exports"), "{log:?}");
}

#[test]
fn the_log_holds_the_last_commands_and_opens_for_the_person_only() {
    let w = World::with(Level::Open);
    for n in 0..205 {
        let command = format!("echo {n} {VALUE}");
        w.service
            .run(&run(&[DB], &command), Some(SESSION), clear, |_| None)
            .unwrap();
    }
    assert_eq!(
        w.service.read_log(Some(SESSION)).unwrap_err().code,
        Code::NotAllowed
    );
    w.approver.then([Click, No]);
    for _ in 0..2 {
        assert_eq!(
            w.service.read_log(None).unwrap_err().code,
            Code::Declined,
            "it takes a touch"
        );
    }
    w.approver.then([Yes]);
    let log = w.service.read_log(None).unwrap();
    assert_eq!(log.len(), 200);
    assert_eq!(log[199].command, "echo 204 [secret:DB_URL_a1b2c3]");
    assert_eq!(log[199].outcome, Outcome::Ran);
}

#[test]
fn checkers_come_and_go_with_a_touch() {
    let w = World::with(Level::Open);
    let s = &w.service;
    let add = || s.add_checker("mine", "/opt/mine/check");
    let file =
        |print: &'static str| move |p: &str| (p == "/opt/mine/check").then(|| print.to_owned());
    let is_trusted = |print| s.checkers_view(file(print)).unwrap().programs[0].is_trusted;
    w.approver.then([Click]);
    assert!(add().is_err());
    assert_eq!(s.checkers().unwrap(), Checkers::default());
    w.approver.then([Yes]);
    add().unwrap();
    assert!(!is_trusted("ab"));
    let asked = w.approver.asked();
    assert!(add().is_err(), "there is one already");
    for (name, path) in [
        ("claude", "/x"),
        ("Jev", "/x"),
        ("a b", "/x"),
        ("ok", "x"),
        ("ok", "/a/../b"),
        ("ok", "/a\u{202e}"),
    ] {
        assert!(s.add_checker(name, path).is_err(), "{name} {path}");
    }
    assert!(s.trust_checker("mine", |_| None).is_err());
    assert_eq!(
        w.approver.asked(),
        asked,
        "what cannot be done is not asked"
    );
    let trust = || s.trust_checker("mine", file("ab"));
    w.approver.then([Click]);
    assert!(trust().is_err());
    w.approver.then([Yes]);
    assert!(trust().unwrap());
    assert!(is_trusted("ab"));
    assert!(
        !is_trusted("cd"),
        "another file is not the one that is trusted"
    );
    assert!(!s.checkers_view(|_| None).unwrap().programs[0].is_trusted);
    let asked = w.approver.asked();
    assert!(!trust().unwrap(), "it is trusted already");
    assert_eq!(w.approver.asked(), asked);
    w.approver.then([No]);
    assert!(
        s.trust_checker("mine", file("cd")).is_err(),
        "a new file asks"
    );
    assert_eq!(
        s.checkers().unwrap().programs[0].trusted.as_deref(),
        Some("ab")
    );
    // 0.4.0 knows no checkers and would drop them: it does not open this store.
    let version = || w.store.data.lock().unwrap().version;
    assert_eq!(version(), 2);
    w.approver.then([Yes]);
    s.remove_checker("mine").unwrap();
    assert_eq!(s.checkers().unwrap().programs, []);
    assert_eq!(version(), 1);
    assert!(s.remove_checker("mine").is_err());
}

#[test]
fn the_key_of_jev_is_in_no_answer() {
    let w = World::with(Level::Open);
    assert!(w.service.remove_checker("jev").is_err());
    w.approver.then([Yes]);
    w.service.set_jev_key().unwrap();
    let view = w.service.checkers_view(|_| None).unwrap();
    assert!(view.jev);
    assert_eq!(w.service.checkers().unwrap().jev_key.unwrap().0, VALUE);
    assert!(!format!("{view:?} {:?}", w.service.checkers()).contains(VALUE));
    w.approver.then([Yes]);
    w.service.remove_checker("JEV").unwrap();
    assert!(!w.service.checkers_view(|_| None).unwrap().jev);
}

#[test]
fn a_store_that_fails_is_never_taken_for_empty() {
    let w = World::with(Level::Open);
    *w.store.fail_save.lock().unwrap() = true;
    w.approver.then([Yes]);
    assert!(w.service.remove(DB, Who::Person).is_err());
    assert!(
        go(&w, None).is_ok(),
        "a failed write changes nothing in memory"
    );
    let w = World::new();
    *w.store.fail_load.lock().unwrap() = true;
    assert!(w.service.add(meta(DB, Level::Open), &value()).is_err());
    *w.store.fail_load.lock().unwrap() = false;
    assert_eq!(
        w.store.data.lock().unwrap().secrets,
        [] as [steward_core::model::Entry; 0]
    );
}

fn serde_json_free(w: &World) -> String {
    let d = w.store.data.lock().unwrap();
    let s = &d.secrets[0].sealed;
    format!("{} {:?} {:?}", s.value, s.open_key, s.locked_keys)
}

#[test]
fn nothing_stored_or_shown_holds_the_value() {
    let w = World::with(Level::Always);
    w.approver.then([Yes]);
    let r = w
        .service
        .run(&run(&[DB], "x"), Some(SESSION), clear, |_| None)
        .unwrap();
    let stored = serde_json_free(&w);
    let all = format!(
        "{r:?} {:?} {:?} {stored}",
        w.service,
        w.store.data.lock().unwrap()
    );
    assert!(!all.contains(VALUE));
    assert!(!w.approver.last().text().contains(VALUE));
    assert_eq!(w.approver.last().expires(), 1_000 + ASK_SECONDS);
    assert_eq!(w.approver.last().question().facts[0].text, ROOT);
}

#[test]
fn a_duplicate_or_bad_secret_is_refused() {
    let w = World::with(Level::Open);
    assert!(w.service.add(meta(DB, Level::Open), &value()).is_err());
    assert!(
        w.service
            .add(meta(OTHER, Level::Open), &steward_core::Secret::new(vec![]))
            .is_err()
    );
    assert_eq!(
        w.service
            .run(&run(&["NOPE_a1b2c3"], "x"), None, clear, |_| None)
            .unwrap_err()
            .code,
        Code::UnknownSecret
    );
    assert_eq!(
        w.service
            .run(&run(&[], "x"), None, clear, |_| None)
            .unwrap_err()
            .code,
        Code::Invalid
    );
}

/// Text from before hidden characters were refused must not lock the secret in its old state.
#[test]
fn an_old_text_with_a_hidden_character_stays_and_a_new_one_is_refused() {
    const ODD: &str = "never print \u{26a0}\u{fe0f} it";
    let w = World::with(Level::Session);
    {
        let mut data = w.store.data.lock().unwrap();
        let meta = &mut data.secrets[0].meta;
        meta.description = ODD.into();
        meta.rules = (1..=2)
            .map(|id| Rule {
                id,
                kind: RuleKind::Ask,
                text: ODD.into(),
                by: Who::Person,
                at: 0,
            })
            .collect();
    }
    // Loaded again, as after an update.
    let w = World {
        service: Service::new(Ports {
            clock: w.clock.clone(),
            random: Arc::new(FakeRandom::default()),
            store: w.store.clone(),
            log: Arc::new(MemoryLog::default()),
            places: vec![w.approver.clone()],
            page: None,
            locks: vec![Arc::new(FakeLock::new("mac"))],
        }),
        ..w
    };
    w.approver.then([Yes, Yes]);
    w.service.rule_remove(DB, Who::Person, 1).unwrap();
    assert!(
        w.service
            .rule_add(DB, Who::Person, RuleKind::Ask, "new \u{200b} one")
            .is_err()
    );
    let described = |text: &str| Edit {
        description: Some(text.into()),
        ..Edit::default()
    };
    assert!(
        w.service
            .edit(DB, Who::Person, described("a\u{a0}b"))
            .is_err()
    );
    w.service.edit(DB, Who::Person, described("plain")).unwrap();
}

// ---- what the checks found ----

fn go_with(
    w: &World,
    session: Option<Session>,
    verdict: impl Fn() -> Verdict,
) -> Result<(), steward_core::Fail> {
    let look = |_: &[Meta], allowed: &dyn Fn(&str) -> bool| {
        if allowed("k") {
            Looked::allowed_once(Vec::new())
        } else {
            looked(verdict())
        }
    };
    w.service
        .run(&run(&[DB], "gh api"), session, look, |_| None)
        .map(drop)
}

fn broken_rule() -> Verdict {
    Verdict::Refuse(Refusal::Rule {
        name: DB.into(),
        id: 1,
        text: "no writes".into(),
    })
}

#[test]
fn a_risky_command_with_an_open_secret_takes_a_click() {
    let w = World::with(Level::Open);
    for (reaction, code) in [(No, Code::Declined), (Silence, Code::Timeout)] {
        w.approver.then([reaction]);
        assert_eq!(go_with(&w, None, risky).unwrap_err().code, code);
    }
    w.approver.then([Yes]);
    assert!(go_with(&w, None, risky).is_ok());
    let q = w.approver.last().question().clone();
    assert_eq!(q.needs(), Needs::Click);
    assert_eq!(q.findings[0].text, "a made-up finding");
    // A secret that a session opened is the same, until it locks again (D91).
    let w = World::with(Level::Session);
    w.approver.then([Yes]);
    go(&w, Some(SESSION)).unwrap();
    w.approver.then([Yes]);
    assert!(go_with(&w, Some(SESSION), risky).is_ok());
    assert_eq!(w.approver.last().question().needs(), Needs::Click);
    w.service.lock_all();
    w.approver.then([Yes]);
    assert!(go_with(&w, Some(SESSION), risky).is_ok());
    assert_eq!(w.approver.last().question().needs(), Needs::Touch);
    assert_eq!(
        w.approver.asked(),
        3,
        "a touch that shows the findings is enough"
    );
}

#[test]
fn a_click_opens_nothing_that_needs_a_touch() {
    let w = World::with(Level::Always);
    w.approver.then([Click, Click, Click]);
    assert_eq!(go(&w, Some(SESSION)), Err(Code::Declined));
    assert!(w.service.remove(DB, Who::Person).is_err());
    let looser = Edit {
        level: Some(Level::Open),
        ..Edit::default()
    };
    assert!(w.service.edit(DB, Who::Person, looser).is_err());
    assert_eq!(
        w.store.data.lock().unwrap().secrets[0].meta.level,
        Level::Always
    );
}

#[test]
fn a_refused_command_runs_at_no_level_and_says_more_each_time() {
    for level in [Level::Open, Level::Session, Level::Always] {
        let w = World::with(level);
        let fail = go_with(&w, Some(SESSION), broken_rule).unwrap_err();
        assert_eq!(fail.code, Code::Refused);
        assert!(
            fail.message
                .contains("breaks rule 1 of DB_URL_a1b2c3: \"no writes\"")
        );
        let second = go_with(&w, Some(SESSION), broken_rule).unwrap_err().message;
        assert!(
            second.contains("DB_URL_a1b2c3: a fake one. Its level"),
            "{second}"
        );
        let third = go_with(&w, Some(SESSION), broken_rule).unwrap_err().message;
        assert!(third.contains("/secret allow-refused"), "{third}");
        assert_eq!(
            w.approver.asked(),
            0,
            "nobody is asked about a refused command"
        );
        // A command that was not refused starts the count again.
        w.approver.then([Yes]);
        go_with(&w, Some(SESSION), || Verdict::Clear).unwrap();
        let again = go_with(&w, Some(SESSION), broken_rule).unwrap_err().message;
        assert!(again.starts_with("refused. This command"), "{again}");
    }
}

#[test]
fn the_person_lets_one_refused_command_through_once() {
    let w = World::with(Level::Open);
    assert!(
        w.service.run_once(Some(SESSION)).is_err(),
        "nothing was refused"
    );
    go_with(&w, Some(SESSION), broken_rule).unwrap_err();
    assert!(
        w.service.run_once(Some(OTHER_SESSION)).is_err(),
        "not in that session"
    );
    w.approver.then([No, Yes]);
    assert!(w.service.run_once(Some(SESSION)).is_err());
    assert!(go_with(&w, Some(SESSION), broken_rule).is_err());
    w.service.run_once(Some(SESSION)).unwrap();
    assert_eq!(w.approver.last().question().needs(), Needs::Touch);
    assert!(go_with(&w, Some(OTHER_SESSION), broken_rule).is_err());
    assert!(go_with(&w, Some(SESSION), broken_rule).is_ok());
    // The log says it was let through, and which rule it broke: "ran" alone looked as if nobody was asked.
    w.approver.then([Yes]);
    let log = w.service.read_log(None).unwrap();
    let last = log.last().unwrap();
    assert_eq!(last.outcome, Outcome::AllowedOnce);
    assert!(last.why.iter().any(|w| w.starts_with("rule 1")), "{last:?}");
    assert!(
        go_with(&w, Some(SESSION), broken_rule).is_err(),
        "only once"
    );
    // And only for ten minutes.
    w.approver.then([Yes]);
    w.service.run_once(Some(SESSION)).unwrap();
    w.clock.advance(601);
    assert!(go_with(&w, Some(SESSION), broken_rule).is_err());
}

#[test]
fn the_persons_words_reach_claude_with_the_no() {
    let w = World::with(Level::Open);
    w.approver.then([NoSaying("use staging")]);
    let fail = go_with(&w, Some(SESSION), risky).unwrap_err();
    assert!(
        fail.message
            .starts_with("The person said no, and: \"use staging\""),
        "{}",
        fail.message
    );
    // The log is the person's: it speaks to them.
    w.approver.then([Yes]);
    let log = w.service.read_log(None).unwrap();
    assert!(
        log.last()
            .unwrap()
            .why
            .contains(&"You said no, and: \"use staging\"".to_owned()),
        "{log:?}"
    );
}

// ---- adding and changing ----

fn asked(by: Who) -> NewSecret {
    NewSecret {
        base: "stripe_key".into(),
        description: "made up".into(),
        home: ROOT.into(),
        by,
        level: Some(Level::Always),
        programs: vec!["curl".into()],
        rules: vec![
            (RuleKind::Block, "no live mode".into()),
            (RuleKind::Ask, "refunds need me".into()),
        ],
    }
}

#[test]
fn a_new_secret_is_one_question() {
    let w = World::new();
    w.approver.then([Choosing("rules", "2")]);
    let v = w.service.add_asked(asked(Who::Agent)).unwrap();
    assert_eq!(w.approver.asked(), 1);
    assert!(v.meta.name.starts_with("STRIPE_KEY_") && v.meta.name.len() == 17);
    assert_eq!(v.meta.level, Level::Always, "as Claude suggested");
    assert_eq!(v.meta.programs, ["curl"]);
    let kept: Vec<_> = v.meta.rules.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(kept, ["refunds need me"], "only the ticked rule");
    w.approver.then([Choosing("level", "open")]);
    let v = w.service.add_asked(asked(Who::Person)).unwrap();
    assert_eq!(v.meta.level, Level::Open, "the person picks another level");
    for reaction in [
        No,
        Silence,
        Choosing("level", "none"),
        Choosing("rules", "9"),
    ] {
        w.approver.then([reaction]);
        assert!(w.service.add_asked(asked(Who::Agent)).is_err());
    }
    assert_eq!(w.store.data.lock().unwrap().secrets.len(), 2);
    let bad = NewSecret {
        base: "1x".into(),
        ..asked(Who::Agent)
    };
    let before = w.approver.asked();
    assert!(w.service.add_asked(bad).is_err());
    assert_eq!(
        w.approver.asked(),
        before,
        "nobody is asked about a bad name"
    );
}

#[test]
fn a_new_value_is_typed_with_the_yes_and_needs_a_touch_where_the_old_one_did() {
    for (level, needs) in [
        (Level::Open, Needs::Click),
        (Level::Session, Needs::Touch),
        (Level::Always, Needs::Touch),
    ] {
        let w = World::with(level);
        *w.approver.types.lock().unwrap() =
            steward_core::Secret::new(b"another-made-up-value".to_vec());
        assert!(new_value(&w.service, Who::Agent).is_err());
        w.approver.then([Yes, Yes]);
        new_value(&w.service, Who::Agent).unwrap();
        let q = w.approver.last().question().clone();
        assert_eq!(q.needs(), needs, "{level:?}");
        assert!(matches!(q.parts[..], [Part::Value { .. }]));
        assert_eq!(go(&w, None).unwrap(), b"another-made-up-value");
    }
}

#[test]
fn a_secret_works_elsewhere_only_after_a_touch() {
    for by in [Who::Person, Who::Agent] {
        let w = World::with(Level::Open);
        let ws = Workspace {
            root: "/wt".into(),
            main_root: Some("/main".into()),
        };
        let mut ask = run(&[DB], "x");
        (ask.workspace, ask.folder) = (ws.clone(), "/wt".into());
        let runs = || {
            w.service
                .run(&ask, Some(SESSION), clear, |_| None)
                .map_err(|f| f.code)
        };
        assert_eq!(runs().unwrap_err(), Code::NotUsable);
        w.approver.then([No]);
        assert!(w.service.allow(DB, by, &ws, None).is_err());
        assert_eq!(w.store.data.lock().unwrap().grants.len(), 0);
        w.approver.then([Choosing("reach", "repo")]);
        let (_, kind) = w.service.allow(DB, by, &ws, None).unwrap();
        assert_eq!(kind, GrantKind::Repo);
        assert_eq!(w.approver.last().question().needs(), Needs::Touch);
        assert_eq!(w.store.data.lock().unwrap().grants[0].key, "/main");
        runs().unwrap();
        // A reach that was not offered is no answer.
        w.approver.then([Choosing("reach", "repo")]);
        assert!(w.service.allow(DB, by, &ws, Some(GrantKind::Path)).is_err());
        // Taking it back is stricter: a click.
        w.approver.then([Yes]);
        assert!(w.service.stop_allowing(DB, by, &ws).unwrap().is_some());
        assert_eq!(w.approver.last().question().needs(), Needs::Click);
        assert_eq!(runs().unwrap_err(), Code::NotUsable);
        let before = w.approver.asked();
        assert!(w.service.stop_allowing(DB, by, &ws).unwrap().is_none());
        assert_eq!(
            w.approver.asked(),
            before,
            "nothing to stop, nothing to ask"
        );
    }
}

#[test]
fn what_is_so_already_is_not_asked() {
    let w = World::with(Level::Open);
    let ws = |root: &str| Workspace {
        root: root.into(),
        main_root: Some("/main".into()),
    };
    let allow = |root: &str, only| {
        let asked = w.approver.asked();
        let (e, kind) = w
            .service
            .allow(DB, Who::Agent, &ws(root), only)
            .map_err(|f| f.code)?;
        assert_eq!(e.changed, w.approver.asked() > asked);
        Ok::<_, Code>((e.changed, kind))
    };
    let (path, repo) = (GrantKind::Path, GrantKind::Repo);
    assert_eq!(allow(ROOT, None), Ok((false, path)), "it was added here");
    assert_eq!(allow(ROOT, Some(path)), Ok((false, path)));
    assert_eq!(
        allow(ROOT, Some(repo)),
        Err(Code::Declined),
        "the other worktrees are more than this folder"
    );
    w.approver.then([Yes, Yes]);
    assert_eq!(allow("/wt", Some(repo)), Ok((true, repo)));
    assert_eq!(allow("/wt", Some(repo)), Ok((false, repo)));
    assert_eq!(allow("/wt", None), Ok((false, repo)));
    assert_eq!(allow("/wt", Some(path)), Ok((true, path)));
    assert_eq!(allow("/wt", Some(path)), Ok((false, path)));

    let asked = w.approver.asked();
    let same = Edit {
        description: Some(" a fake one ".into()),
        ..Edit::default()
    };
    let e = w.service.edit(DB, Who::Agent, same.clone()).unwrap();
    assert!(!e.changed);
    assert_eq!(w.approver.asked(), asked);
    // Nor do the person's words become Claude's when something else changes with them.
    w.approver.then([Click]);
    let stricter = Edit {
        level: Some(Level::Always),
        ..same
    };
    let e = w.service.edit(DB, Who::Agent, stricter).unwrap();
    assert!(e.changed);
    assert_eq!(e.secret.meta.described_by, Who::Person);
}

#[test]
fn a_folder_that_climbs_is_refused_before_anybody_is_asked() {
    let w = World::with(Level::Open);
    let ws = Workspace {
        root: "/work/x/../y".into(),
        main_root: None,
    };
    assert!(w.service.allow(DB, Who::Person, &ws, None).is_err());
    let climbing = NewSecret {
        home: "/work/repo/../other".into(),
        ..asked(Who::Agent)
    };
    assert!(w.service.add_asked(climbing).is_err());
    assert_eq!(w.approver.asked(), 0);
    assert!(!steward_core::policy::covers("/work", "/work/../other"));
}

#[test]
fn vanished_folders_lose_their_grants() {
    let w = World::with(Level::Open);
    w.approver.then([Yes, Yes]);
    for root in ["/gone", "/kept"] {
        let ws = Workspace {
            root: root.into(),
            main_root: None,
        };
        w.service.allow(DB, Who::Person, &ws, None).unwrap();
    }
    let (_, grants) = w.service.list(|p| p != "/gone").unwrap();
    assert_eq!(
        grants.iter().map(|g| g.key.as_str()).collect::<Vec<_>>(),
        ["/kept"]
    );
    assert_eq!(w.store.data.lock().unwrap().grants.len(), 1);
}

#[test]
fn claude_can_only_make_it_stricter_and_the_person_is_asked() {
    let w = World::with(Level::Session);
    let level = |l, by| {
        let before = w.approver.asked();
        let edit = Edit {
            level: Some(l),
            ..Edit::default()
        };
        w.service
            .edit(DB, by, edit)
            .map(|e| {
                assert_eq!(e.changed, w.approver.asked() > before);
                e.secret.meta.level
            })
            .map_err(|f| f.code)
    };
    assert_eq!(level(Level::Open, Who::Agent), Err(Code::NotAllowed));
    assert_eq!(w.approver.asked(), 0);
    assert_eq!(level(Level::Always, Who::Agent), Err(Code::Declined));
    w.approver.then([Yes]);
    assert_eq!(level(Level::Always, Who::Agent), Ok(Level::Always));
    assert_eq!(w.approver.last().question().needs(), Needs::Click);
    assert_eq!(level(Level::Session, Who::Person), Err(Code::Declined));
    assert_eq!(w.approver.last().question().needs(), Needs::Touch);
    w.approver.then([Yes, Yes]);
    assert_eq!(level(Level::Session, Who::Person), Ok(Level::Session));
    assert_eq!(level(Level::Open, Who::Person), Ok(Level::Open));
    assert_eq!(go(&w, None).unwrap(), VALUE.as_bytes());
    let key = w.store.data.lock().unwrap().secrets[0]
        .sealed
        .open_key
        .clone()
        .unwrap();
    w.approver.then([Yes, Yes]);
    assert_eq!(level(Level::Always, Who::Agent), Ok(Level::Always));
    assert!(
        !serde_json_free(&w).contains(&key),
        "the unprotected key is gone"
    );
    assert_eq!(
        go(&w, None).unwrap(),
        VALUE.as_bytes(),
        "the value survives every change"
    );
    let before = w.approver.asked();
    assert_eq!(level(Level::Always, Who::Person), Ok(Level::Always));
    assert_eq!(
        w.approver.asked(),
        before,
        "nothing different, nothing to ask"
    );
}

#[test]
fn rules_loosen_only_with_a_touch() {
    for level in [Level::Open, Level::Session] {
        let w = World::with(level);
        let add = |by| w.service.rule_add(DB, by, RuleKind::Block, "no writes");
        assert!(add(Who::Agent).is_err(), "Claude's rule is asked about");
        assert!(add(Who::Person).is_err(), "and so is the person's");
        w.approver.then([Click]);
        let (_, id) = add(Who::Person).unwrap();
        assert_eq!(w.approver.asked(), 3);
        let code = |r: Result<steward_core::model::View, steward_core::Fail>| {
            r.map(drop).map_err(|f| f.code)
        };
        assert_eq!(
            code(w.service.rule_remove(DB, Who::Agent, id)),
            Err(Code::NotAllowed)
        );
        assert_eq!(
            code(
                w.service
                    .rule_kind(DB, Who::Person, id, RuleKind::Ask)
                    .map(|e| e.secret)
            ),
            Err(Code::Declined)
        );
        assert_eq!(w.approver.last().question().needs(), Needs::Touch);
        w.approver.then([Yes]);
        assert_eq!(
            w.service
                .rule_remove(DB, Who::Person, id)
                .unwrap()
                .meta
                .rules,
            [] as [Rule; 0]
        );
    }
}

#[test]
fn a_question_goes_to_a_place_that_can_answer_it() {
    let page = Arc::new(steward_testkit::fakes::FakeApprover {
        strongest: Needs::Click,
        ..Default::default()
    });
    let w = World::with(Level::Open);
    let service = Service::new(Ports {
        clock: w.clock.clone(),
        random: Arc::new(FakeRandom::default()),
        store: w.store.clone(),
        log: Arc::new(MemoryLog::default()),
        places: vec![page.clone(), w.approver.clone()],
        page: None,
        locks: vec![Arc::new(FakeLock::new("mac"))],
    });
    let _ = new_value(&service, Who::Agent);
    assert_eq!((page.asked(), w.approver.asked()), (1, 0));
    let _ = service.remove(DB, Who::Person);
    assert_eq!((page.asked(), w.approver.asked()), (1, 1));
}

/// The checks and a window can take minutes. What the person limits meanwhile counts for that command too.
#[test]
fn a_limit_set_while_a_command_waits_stops_it() {
    let changes: [(&str, fn(&World)); 4] = [
        ("a rule", |w| {
            w.service
                .rule_add(DB, Who::Person, RuleKind::Block, "no writes")
                .unwrap();
        }),
        ("a level", |w| {
            let level = Some(Level::Always);
            let edit = Edit {
                level,
                ..Edit::default()
            };
            w.service.edit(DB, Who::Person, edit).unwrap();
        }),
        ("a new value", |w| {
            w.approver.then([Yes]);
            new_value(&w.service, Who::Person).unwrap();
        }),
        ("a removal", |w| {
            w.service.remove(DB, Who::Person).unwrap();
        }),
    ];
    for (what, change) in changes {
        let w = World::with(Level::Open);
        w.approver.then([Yes]);
        let run = w.service.run(
            &run(&[DB], "true"),
            None,
            |_, _| {
                change(&w);
                looked(Verdict::Clear)
            },
            |_| None,
        );
        assert!(run.is_err(), "{what}");
    }
    assert!(go(&World::with(Level::Open), None).is_ok());
}

/// The page (D148, D149, D151): asked only when the person chose it, which needs a passkey added with a touch.
mod page {
    use super::*;
    use steward_core::model::{Place, STORE_VERSION};

    const ID: &str = "made-up-credential-id_1";
    const KEY: &str = "AQIDBA";

    fn with_page() -> (World, Service, Arc<steward_testkit::fakes::FakeApprover>) {
        let page = Arc::new(steward_testkit::fakes::FakeApprover {
            strongest: Needs::Click,
            ..Default::default()
        });
        let w = World::with(Level::Open);
        let service = Service::new(Ports {
            clock: w.clock.clone(),
            random: Arc::new(FakeRandom::default()),
            store: w.store.clone(),
            log: Arc::new(MemoryLog::default()),
            places: vec![w.approver.clone()],
            page: Some(page.clone()),
            locks: vec![Arc::new(FakeLock::new("mac"))],
        });
        (w, service, page)
    }

    #[test]
    fn the_page_is_not_asked_until_the_person_chooses_it() {
        let (w, service, page) = with_page();
        w.approver.then([Yes]);
        let _ = new_value(&service, Who::Agent);
        assert_eq!((page.asked(), w.approver.asked()), (0, 1));
    }

    #[test]
    fn choosing_the_page_needs_a_passkey_first_and_asks_nobody_without_one() {
        let (w, service, page) = with_page();
        let refused = service.choose_place(Place::Page).unwrap_err();
        assert_eq!(refused.code, Code::Invalid, "{}", refused.message);
        assert_eq!((page.asked(), w.approver.asked()), (0, 0));
        assert_eq!(service.page_settings().unwrap().place, Place::Mac);
    }

    #[test]
    fn a_passkey_is_added_only_with_a_touch_at_the_mac() {
        let (w, service, page) = with_page();
        w.approver.then([No]);
        assert!(
            service
                .add_page_passkey(ID, KEY, "today", &|_| true)
                .is_err()
        );
        assert_eq!(service.page_settings().unwrap().passkeys, vec![]);
        w.approver.then([Click]);
        assert!(
            service
                .add_page_passkey(ID, KEY, "today", &|_| true)
                .is_err(),
            "a click is not a touch"
        );
        assert_eq!(service.page_settings().unwrap().passkeys, vec![]);
        w.approver.then([Yes]);
        service
            .add_page_passkey(ID, KEY, "today", &|_| true)
            .unwrap();
        let keys = service.page_settings().unwrap().passkeys;
        assert_eq!(
            (keys.len(), keys[0].id.as_str(), keys[0].public_key.as_str()),
            (1, ID, KEY)
        );
        assert_eq!(page.asked(), 0, "the page never approves its own passkey");
        w.approver.then([Yes]);
        assert!(
            service
                .add_page_passkey(ID, KEY, "today", &|_| true)
                .is_err(),
            "the same passkey twice"
        );
        assert!(
            service
                .add_page_passkey("not base64url!", KEY, "today", &|_| true)
                .is_err()
        );
    }

    #[test]
    fn once_chosen_a_click_question_goes_to_the_page_and_a_touch_one_to_the_mac() {
        let (w, service, page) = with_page();
        w.approver.then([Yes, Yes]);
        service
            .add_page_passkey(ID, KEY, "today", &|_| true)
            .unwrap();
        assert!(service.choose_place(Place::Page).unwrap());
        assert_eq!(w.store.data.lock().unwrap().version, STORE_VERSION);
        // A new value needs a click with this level, but it is typed at this Mac: the Mac window.
        let before = w.approver.asked();
        w.approver.then([Yes]);
        let _ = new_value(&service, Who::Agent);
        assert_eq!((page.asked(), w.approver.asked()), (0, before + 1));
        // A new description needs a click and takes no value: the page.
        page.then([Yes]);
        let edit = Edit {
            description: Some("another".into()),
            ..Edit::default()
        };
        let _ = service.edit(DB, Who::Agent, edit);
        assert_eq!(page.asked(), 1);
        // Removing the secret needs a touch: the Mac.
        let asked = w.approver.asked();
        w.approver.then([Yes]);
        let _ = service.remove(DB, Who::Person);
        assert_eq!((page.asked(), w.approver.asked()), (1, asked + 1));
        // Back to the Mac window is a click, asked at the page as the chosen place.
        page.then([Yes]);
        assert!(service.choose_place(Place::Mac).unwrap());
        assert_eq!(service.page_settings().unwrap().place, Place::Mac);
    }

    /// With nobody watching the page, its question goes to the Mac window at once (D158), not to a page that waits
    /// unseen and fails a minute later.
    #[test]
    fn a_page_nobody_watches_leaves_its_question_to_the_mac() {
        let (w, service, page) = with_page();
        w.approver.then([Yes, Yes]);
        service
            .add_page_passkey(ID, KEY, "today", &|_| true)
            .unwrap();
        assert!(service.choose_place(Place::Page).unwrap());
        page.away.store(true, std::sync::atomic::Ordering::SeqCst);
        let asked = w.approver.asked();
        w.approver.then([Yes]);
        let edit = Edit {
            description: Some("another".into()),
            ..Edit::default()
        };
        service.edit(DB, Who::Agent, edit).unwrap();
        assert_eq!((page.asked(), w.approver.asked()), (0, asked + 1));
        // Watched again: the page.
        page.away.store(false, std::sync::atomic::Ordering::SeqCst);
        page.then([Yes]);
        let edit = Edit {
            description: Some("a third".into()),
            ..Edit::default()
        };
        service.edit(DB, Who::Agent, edit).unwrap();
        assert_eq!((page.asked(), w.approver.asked()), (1, asked + 1));
    }

    /// The code the Mac shows must come back from the page (D154): a key offered by a program that did not see it is
    /// refused, also after the person's touch.
    #[test]
    fn a_passkey_whose_page_did_not_type_the_macs_code_is_not_added() {
        let (w, service, _) = with_page();
        w.approver.then([Yes]);
        let shown = std::sync::Mutex::new(String::new());
        let refused = service
            .add_page_passkey(ID, KEY, "today", &|code| {
                code.clone_into(&mut shown.lock().unwrap());
                false
            })
            .unwrap_err();
        assert_eq!(refused.code, Code::Declined, "{}", refused.message);
        assert_eq!(service.page_settings().unwrap().passkeys, vec![]);
        let code = shown.lock().unwrap().clone();
        assert_eq!(code.len(), 9, "{code}");
        let seen = w.approver.seen.lock().unwrap();
        assert!(
            seen.last().unwrap().contains(&code),
            "the question shows the code"
        );
    }

    #[test]
    fn a_store_without_page_settings_keeps_a_number_older_helpers_read() {
        let (w, service, _) = with_page();
        w.approver.then([Yes]);
        let _ = new_value(&service, Who::Agent);
        assert!(w.store.data.lock().unwrap().version < STORE_VERSION);
    }
}
