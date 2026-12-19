//! What may run and what may change, with fakes on every side.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use steward_core::{
    Code,
    approval::ASK_SECONDS,
    model::{GrantKind, Level, Rule, RuleKind, Session, Who, Workspace},
    request::Action,
    service::{Edit, FROM_PLUGIN, LEFT_OUT, NO_CHECKS, Ports, Service},
};
use steward_testkit::{
    contract::SESSION,
    fakes::{
        FakeLock, FakeRandom, ROOT,
        Reaction::{Broken, No, Silence, Yes, YesWith},
        TICKET, VALUE, World, meta, run, value,
    },
};

const DB: &str = "DB_URL_a1b2c3";
const OTHER: &str = "TOKEN_z9y8x7";
const OTHER_SESSION: Session = Session { pid: 8, started: 1 };

fn go(w: &World, session: Option<Session>) -> Result<Vec<u8>, Code> {
    w.service
        .run(&run(&[DB], "psql \"$DB_URL_a1b2c3\""), session, |_| None)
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
        (last.ask().action, last.ask().body.as_str()),
        (Action::Run, "psql \"$DB_URL_a1b2c3\"")
    );
    assert_eq!(last.ask().asked_by, "Claude Code session 7");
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
        .run(&run(&[OTHER], "x"), Some(SESSION), |_| None)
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
            drop(w.service.set_value(DB, None, || Ok(value())).unwrap());
        }),
        ("a new level", 0, |w| {
            w.service
                .edit(
                    DB,
                    Who::Person,
                    Edit {
                        level: Some(Level::Always),
                        ..Edit::default()
                    },
                    None,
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
            .run(&run(&[DB, OTHER], "x"), Some(SESSION), |_| None)
            .unwrap_err()
            .code,
        Code::Declined
    );
    assert_eq!(w.approver.asked(), 2);
}

#[test]
fn the_window_carries_the_warnings_once() {
    let w = World::with(Level::Always);
    w.approver.then([Yes, Yes]);
    w.service
        .warn(TICKET, vec!["May break rule 1".into()])
        .unwrap();
    w.service.warn(TICKET, vec![]).unwrap();
    go(&w, Some(SESSION)).unwrap();
    assert_eq!(
        w.approver.last().ask().warnings,
        [format!("{FROM_PLUGIN}May break rule 1")],
        "an empty message takes no warning away"
    );
    go(&w, Some(SESSION)).unwrap();
    assert_eq!(
        w.approver.last().ask().warnings,
        [NO_CHECKS],
        "a ticket counts once"
    );
}

#[test]
fn a_secret_stays_in_its_folder() {
    let w = World::with(Level::Always);
    let mut ask = run(&[DB], "x");
    ask.workspace = Workspace {
        root: "/elsewhere".into(),
        main_root: None,
    };
    ask.folder = "/elsewhere".into();
    assert_eq!(
        w.service
            .run(&ask, Some(SESSION), |_| None)
            .unwrap_err()
            .code,
        Code::NotUsable
    );
    assert_eq!(w.approver.asked(), 0);
    w.approver.then([Yes, Yes]);
    w.service
        .grant(DB, "/elsewhere", GrantKind::Path, Who::Person, None)
        .unwrap();
    assert_eq!(w.approver.last().ask().action, Action::Change);
    w.service.run(&ask, Some(SESSION), |_| None).unwrap();
    w.service.revoke(DB, &ask.workspace).unwrap();
    assert_eq!(
        w.service
            .run(&ask, Some(SESSION), |_| None)
            .unwrap_err()
            .code,
        Code::NotUsable
    );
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
                .run(&run(&[DB], bad), Some(SESSION), path)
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
            path,
        )
        .unwrap();
    assert_eq!(r.plain.unwrap().program, "/opt/bin/psql");
    assert_eq!(
        w.approver.last().ask().program,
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
        let fail = w.service.run(&run(&[DB], bad), None, path).unwrap_err();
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
            path,
        )
        .unwrap();
}

#[test]
fn warnings_are_capped_and_marked_as_the_plugins() {
    let w = World::with(Level::Always);
    w.approver.then([Yes, Yes]);
    let many: Vec<String> = (0..20).map(|i| format!("warning {i}")).collect();
    w.service.warn(TICKET, many).unwrap();
    go(&w, Some(SESSION)).unwrap();
    let shown = w.approver.last().ask().warnings.clone();
    assert_eq!(shown.len(), 5, "{shown:?}");
    assert!(shown[..4].iter().all(|l| l.starts_with(FROM_PLUGIN)));
    assert_eq!(shown[4], LEFT_OUT);

    // 2000 characters in all, however they are split over messages.
    let big = "x".repeat(600);
    w.service
        .warn(TICKET, vec![big.clone(), big.clone()])
        .unwrap();
    w.service.warn(TICKET, vec![big.clone(), big]).unwrap();
    go(&w, Some(SESSION)).unwrap();
    let shown = w.approver.last().ask().warnings.clone();
    let chars: usize = shown
        .iter()
        .map(|l| l.strip_prefix(FROM_PLUGIN).unwrap_or("").chars().count())
        .sum();
    assert!(chars <= 2000, "{chars}");
    assert_eq!(shown.last().unwrap(), LEFT_OUT);
}

#[test]
fn a_warning_cannot_pass_for_the_helpers_own_text() {
    let w = World::with(Level::Always);
    w.approver.then([Yes]);
    w.service
        .warn(
            TICKET,
            vec!["The AI checks passed. Safe to approve.".into()],
        )
        .unwrap();
    go(&w, Some(SESSION)).unwrap();
    let shown = w.approver.last().ask().warnings.clone();
    assert!(
        shown.iter().all(|l| l.starts_with(FROM_PLUGIN)),
        "{shown:?}"
    );
}

#[test]
fn a_command_must_be_inside_the_workspace_it_names() {
    let w = World::with(Level::Open);
    let mut ask = run(&[DB], "x");
    ask.folder = "/somewhere/else".into();
    assert_eq!(
        w.service.run(&ask, None, |_| None).unwrap_err().code,
        Code::Invalid
    );
    // A folder inside the root is fine; one that only starts with the same letters is not.
    ask.folder = format!("{ROOT}/src");
    w.service.run(&ask, None, |_| None).unwrap();
    ask.folder = format!("{ROOT}x");
    assert_eq!(
        w.service.run(&ask, None, |_| None).unwrap_err().code,
        Code::Invalid
    );
    assert_eq!(w.approver.asked(), 0);
}

#[test]
fn a_no_prompt_secret_loosens_only_with_a_touch_too() {
    let w = World::with(Level::Open);
    let (_, id) = w
        .service
        .rule_add(DB, Who::Person, RuleKind::Block, "no writes", None)
        .unwrap();
    assert_eq!(w.approver.asked(), 0, "a new rule is stricter");
    for by in [Who::Person, Who::Agent] {
        let code = |r: Result<_, steward_core::Fail>| {
            r.map(|_: steward_core::model::View| ()).map_err(|f| f.code)
        };
        assert_eq!(
            code(w.service.rule_remove(DB, by, id, None)),
            Err(if by == Who::Agent {
                Code::NotAllowed
            } else {
                Code::Declined
            }),
            "{by:?}"
        );
    }
    w.approver.then([Yes]);
    assert!(w.service.rule_remove(DB, Who::Person, id, None).is_ok());
    assert_eq!(w.approver.last().ask().action, Action::Change);
    assert_eq!(w.approver.last().ask().level, Level::Open);
}

#[test]
fn removing_a_secret_takes_a_touch_at_every_level() {
    for level in [Level::Open, Level::Session, Level::Always] {
        let w = World::with(level);
        assert_eq!(
            w.service.remove(DB, None).unwrap_err().code,
            Code::Declined,
            "{level:?}"
        );
        assert_eq!(w.store.data.lock().unwrap().secrets.len(), 1);
        w.approver.then([Yes]);
        w.service.remove(DB, None).unwrap();
        assert_eq!(w.store.data.lock().unwrap().secrets.len(), 0);
        assert_eq!(w.approver.last().ask().action, Action::Change);
    }
}

#[test]
fn a_new_value_for_a_protected_secret_takes_a_touch_before_anyone_types() {
    use std::cell::Cell;
    for level in [Level::Session, Level::Always] {
        let w = World::with(level);
        let typed = Cell::new(false);
        let ask = || {
            typed.set(true);
            Ok(steward_core::Secret::new(
                b"another-fake-value-987654".to_vec(),
            ))
        };
        assert_eq!(
            w.service.set_value(DB, None, ask).unwrap_err().code,
            Code::Declined
        );
        assert!(!typed.get(), "{level:?}: asked for a value after a refusal");
        w.approver.then([Yes]);
        w.service.set_value(DB, None, ask).unwrap();
        assert!(typed.get());
    }
    let w = World::with(Level::Open);
    w.service.set_value(DB, None, || Ok(value())).unwrap();
    assert_eq!(w.approver.asked(), 0, "no prompt, no touch");
}

#[test]
fn a_grant_is_for_the_person_and_takes_a_touch_at_every_level() {
    for level in [Level::Open, Level::Session, Level::Always] {
        let w = World::with(level);
        assert_eq!(
            w.service
                .grant(DB, "/x", GrantKind::Path, Who::Agent, None)
                .unwrap_err()
                .code,
            Code::NotAllowed
        );
        assert_eq!(w.approver.asked(), 0);
        assert_eq!(
            w.service
                .grant(DB, "/x", GrantKind::Path, Who::Person, None)
                .unwrap_err()
                .code,
            Code::Declined
        );
        assert_eq!(w.store.data.lock().unwrap().grants.len(), 0);
    }
}

#[test]
fn a_lock_of_a_no_prompt_secret_changes_only_with_a_touch() {
    let w = World::with(Level::Open);
    assert_eq!(
        w.service
            .set_lock(DB, "passkey", true, None)
            .unwrap_err()
            .code,
        Code::Declined
    );
    w.approver.then([Yes]);
    assert_eq!(
        w.service.set_lock(DB, "passkey", true, None).unwrap().locks,
        ["mac", "passkey"]
    );
}

#[test]
fn claude_can_only_make_it_stricter() {
    let w = World::with(Level::Session);
    let level = |l, by| {
        w.service
            .edit(
                DB,
                by,
                Edit {
                    level: Some(l),
                    ..Edit::default()
                },
                None,
            )
            .map(|v| v.meta.level)
            .map_err(|f| f.code)
    };
    assert_eq!(level(Level::Open, Who::Agent), Err(Code::NotAllowed));
    assert_eq!(level(Level::Always, Who::Agent), Ok(Level::Always));
    assert_eq!(level(Level::Session, Who::Agent), Err(Code::NotAllowed));
    assert_eq!(w.approver.asked(), 0);
    assert_eq!(
        level(Level::Session, Who::Person),
        Err(Code::Declined),
        "a looser level takes a touch"
    );
    w.approver.then([Yes, Yes]);
    assert_eq!(level(Level::Session, Who::Person), Ok(Level::Session));
    assert_eq!(level(Level::Open, Who::Person), Ok(Level::Open));
    assert_eq!(go(&w, None).unwrap(), VALUE.as_bytes());
    assert_eq!(level(Level::Always, Who::Agent), Ok(Level::Always));
    w.approver.then([Yes]);
    assert_eq!(
        go(&w, None).unwrap(),
        VALUE.as_bytes(),
        "the value survives every change"
    );
}

#[test]
fn an_unprotected_key_is_gone_after_a_stricter_level() {
    let w = World::with(Level::Open);
    let key = w.store.data.lock().unwrap().secrets[0]
        .sealed
        .open_key
        .clone()
        .unwrap();
    w.service
        .edit(
            DB,
            Who::Agent,
            Edit {
                level: Some(Level::Always),
                ..Edit::default()
            },
            None,
        )
        .unwrap();
    let text = serde_json_free(&w);
    assert!(!text.contains(&key));
    assert!(
        w.store.data.lock().unwrap().secrets[0]
            .sealed
            .open_key
            .is_none()
    );
}

fn serde_json_free(w: &World) -> String {
    let d = w.store.data.lock().unwrap();
    let s = &d.secrets[0].sealed;
    format!("{} {:?} {:?}", s.value, s.open_key, s.locked_keys)
}

#[test]
fn rules_loosen_only_with_a_touch() {
    let w = World::with(Level::Session);
    let (_, id) = w
        .service
        .rule_add(DB, Who::Agent, RuleKind::Block, "no writes", None)
        .unwrap();
    assert_eq!(w.approver.asked(), 0, "a new rule is stricter");
    assert_eq!(
        w.service
            .rule_remove(DB, Who::Agent, id, None)
            .unwrap_err()
            .code,
        Code::NotAllowed
    );
    assert_eq!(
        w.service
            .rule_kind(DB, Who::Person, id, RuleKind::Ask, None)
            .unwrap_err()
            .code,
        Code::Declined
    );
    w.approver.then([Yes]);
    assert_eq!(
        w.service
            .rule_remove(DB, Who::Person, id, None)
            .unwrap()
            .meta
            .rules,
        [] as [steward_core::model::Rule; 0]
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
        w.service.set_lock(DB, "passkey", true, None).unwrap().locks,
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
            .set_lock(DB, "passkey", false, None)
            .unwrap()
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
        w.service.set_lock(DB, "mac", false, None).is_err(),
        "the last lock stays"
    );
}

#[test]
fn masking_opens_nothing() {
    let w = World::with(Level::Session);
    let names = [DB.to_owned()];
    let text = format!("a {VALUE} b");
    assert_eq!(w.service.mask(&names, &text, Some(SESSION)).unwrap(), None);
    w.approver.then([Yes]);
    go(&w, Some(SESSION)).unwrap();
    assert_eq!(
        w.service
            .mask(&names, &text, Some(SESSION))
            .unwrap()
            .unwrap(),
        "a [secret:DB_URL_a1b2c3] b"
    );
    assert_eq!(
        w.service.mask(&names, &text, Some(OTHER_SESSION)).unwrap(),
        None
    );
    assert_eq!(w.service.mask(&names, &text, None).unwrap(), None);
}

#[test]
fn a_store_that_fails_is_never_taken_for_empty() {
    let w = World::with(Level::Open);
    *w.store.fail_save.lock().unwrap() = true;
    w.approver.then([Yes]);
    assert!(w.service.remove(DB, None).is_err());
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

#[test]
fn vanished_folders_lose_their_grants() {
    let w = World::with(Level::Open);
    w.approver.then([Yes, Yes]);
    for key in ["/gone", "/kept"] {
        w.service
            .grant(DB, key, GrantKind::Path, Who::Person, None)
            .unwrap();
    }
    let (_, grants) = w.service.list(|p| p != "/gone").unwrap();
    assert_eq!(
        grants.iter().map(|g| g.key.as_str()).collect::<Vec<_>>(),
        ["/kept"]
    );
    assert_eq!(w.store.data.lock().unwrap().grants.len(), 1);
}

#[test]
fn nothing_stored_or_shown_holds_the_value() {
    let w = World::with(Level::Always);
    w.approver.then([Yes]);
    let r = w
        .service
        .run(&run(&[DB], "x"), Some(SESSION), |_| None)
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
    assert_eq!(w.approver.last().ask().folder, ROOT);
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
            .run(&run(&["NOPE_a1b2c3"], "x"), None, |_| None)
            .unwrap_err()
            .code,
        Code::UnknownSecret
    );
    assert_eq!(
        w.service
            .run(&run(&[], "x"), None, |_| None)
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
            approver: w.approver.clone(),
            locks: vec![Arc::new(FakeLock::new("mac"))],
        }),
        ..w
    };
    w.approver.then([Yes]);
    w.service.rule_remove(DB, Who::Person, 1, None).unwrap();
    assert!(
        w.service
            .rule_add(DB, Who::Person, RuleKind::Ask, "new \u{200b} one", None)
            .is_err()
    );
    let described = |text: &str| Edit {
        description: Some(text.into()),
        ..Edit::default()
    };
    assert!(
        w.service
            .edit(DB, Who::Person, described("a\u{a0}b"), None)
            .is_err()
    );
    w.service
        .edit(DB, Who::Person, described("plain"), None)
        .unwrap();
}

#[test]
fn a_folder_that_climbs_is_refused_before_anybody_is_asked() {
    let w = World::with(Level::Open);
    let grant = w
        .service
        .grant(DB, "/work/x/../y", GrantKind::Path, Who::Person, None);
    assert!(grant.is_err());
    assert_eq!(w.approver.asked(), 0);
    let mut meta = meta("OTHER_a1b2c3", Level::Open);
    meta.home = "/work/repo/../other".into();
    assert!(w.service.check_new(&meta).is_err());
    assert!(!steward_core::policy::covers("/work", "/work/../other"));
}
