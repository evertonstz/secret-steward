//! Who may use a secret where, and what counts as loosening it.

use crate::{
    Fail,
    model::{Grant, GrantKind, Meta, Rule, RuleKind, Workspace},
    request::is_hidden,
};

pub const DESCRIPTION_MAX: usize = 160;
pub const RULE_MAX: usize = 240;
pub const RULES_MAX: usize = 8;
pub const PROGRAMS_MAX: usize = 8;
pub const PROGRAM_MAX: usize = 1024;
pub const VALUE_MAX: usize = 64 * 1024;
pub const CHECKERS_MAX: usize = 4;
/// The name of the built-in checker that needs a key.
pub const JEV: &str = "jev";

/// An outside checker. Its name stands in the window beside its findings, so it can hold no sentence and cannot pass for a
/// built-in one.
pub fn check_checker(name: &str, path: &str) -> Result<(), Fail> {
    let is_plain = (2..=24).contains(&name.len())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if !is_plain {
        return Err(Fail::invalid(
            "A checker's name is 2 to 24 letters, digits, - or _.",
        ));
    }
    if [JEV, "claude", "haiku", "secret-steward"].contains(&name.to_ascii_lowercase().as_str()) {
        return Err(Fail::invalid(format!("The name {name} is taken.")));
    }
    if path.chars().count() > PROGRAM_MAX || path.chars().any(is_hidden) {
        return Err(Fail::invalid("The path of the checker is not plain text."));
    }
    check_folder(path)
        .map_err(|_| Fail::invalid("The checker must be an absolute path without \"..\"."))
}

fn trim(path: &str) -> &str {
    if path.len() > 1 {
        path.trim_end_matches('/')
    } else {
        path
    }
}

/// Whether a path leaves a folder it names: `/a/foo/../bar`.
fn climbs(path: &str) -> bool {
    path.split('/').any(|part| part == "..")
}

/// A folder a secret belongs to or is granted to.
pub fn check_folder(path: &str) -> Result<(), Fail> {
    if !path.starts_with('/') || path.chars().any(char::is_control) || climbs(path) {
        return Err(Fail::invalid(
            "The folder must be an absolute path without \"..\".",
        ));
    }
    Ok(())
}

/// True when `path` is `key` or inside it; `/a/foo` does not cover `/a/foobar`. A path that climbs (`/a/foo/../bar`) is
/// in no folder: only its text starts like one.
pub fn covers(key: &str, path: &str) -> bool {
    if climbs(key) || climbs(path) {
        return false;
    }
    let (key, path) = (trim(key), trim(path));
    path == key
        || path
            .strip_prefix(key)
            .is_some_and(|rest| key == "/" || rest.starts_with('/'))
}

pub fn reaches(grant: &Grant, ws: &Workspace) -> bool {
    match grant.kind {
        GrantKind::Path => covers(&grant.key, &ws.root),
        GrantKind::Repo => ws.main_root.as_deref() == Some(grant.key.as_str()),
    }
}

/// A secret is usable where it was added, and where a grant of its own reaches (D5, D6).
pub fn is_usable(secret: &Meta, grants: &[Grant], ws: &Workspace) -> bool {
    reach_now(secret, grants, ws, None).is_some()
}

/// The reach that lets a secret work in a workspace already: the one named by `only`, or any. `None`: it has to be asked.
pub fn reach_now(
    secret: &Meta,
    grants: &[Grant],
    ws: &Workspace,
    only: Option<GrantKind>,
) -> Option<GrantKind> {
    let has = |kind| {
        (kind == GrantKind::Path && covers(&secret.home, &ws.root))
            || grants
                .iter()
                .any(|g| g.name == secret.name && g.kind == kind && reaches(g, ws))
    };
    [GrantKind::Path, GrantKind::Repo]
        .into_iter()
        .find(|k| only.is_none_or(|o| o == *k) && has(*k))
}

/// Whether `new` protects less than `old` in any way.
pub fn is_looser(old: &Meta, new: &Meta) -> bool {
    let is_kept = |rule: &Rule| {
        new.rules.iter().any(|r| {
            // No operation changes the words of a rule. One that did could take the limit out of it.
            r.id == rule.id
                && r.text == rule.text
                && (rule.kind == RuleKind::Ask || r.kind == RuleKind::Block)
        })
    };
    let widens = !old.programs.is_empty()
        && (new.programs.is_empty() || new.programs.iter().any(|p| !old.programs.contains(p)));
    new.level < old.level || !old.rules.iter().all(is_kept) || widens
}

fn one_line(what: &str, text: &str, max: usize) -> Result<(), Fail> {
    if text.trim().is_empty() {
        return Err(Fail::invalid(format!("The {what} is empty.")));
    }
    if text.chars().any(char::is_control) {
        return Err(Fail::invalid(format!("The {what} must be one line.")));
    }
    if text.chars().count() > max {
        return Err(Fail::invalid(format!(
            "The {what} is longer than {max} characters."
        )));
    }
    Ok(())
}

/// The base of a new name, from what was typed: capitals, and without a suffix in the shape of ours. The suffix must hold
/// a digit: else the last word of `API_SECRET` would be cut off.
pub fn clean_base(typed: &str) -> Result<String, Fail> {
    let upper = typed.trim().to_ascii_uppercase();
    let base = match upper.rsplit_once('_') {
        Some((base, end))
            if end.len() == 6
                && end.chars().all(|c| c.is_ascii_alphanumeric())
                && end.contains(|c: char| c.is_ascii_digit()) =>
        {
            base
        }
        _ => &upper,
    };
    check_name(&format!("{base}_aaaaaa"), base).map_err(|_| {
        Fail::invalid("The base name must be 2 to 41 characters: capital letters, digits and underscores, starting with a letter, for example GITHUB_TOKEN.")
    })?;
    Ok(base.to_owned())
}

/// `BASE_xxxxxx`: the shape the plugin looks for in a command.
fn check_name(name: &str, base: &str) -> Result<(), Fail> {
    let base_ok = (2..=41).contains(&base.len())
        && base.starts_with(|c: char| c.is_ascii_uppercase())
        && base
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
    let suffix = name
        .strip_prefix(base)
        .and_then(|r| r.strip_prefix('_'))
        .unwrap_or_default();
    if base_ok
        && suffix.len() == 6
        && suffix
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
    {
        Ok(())
    } else {
        Err(Fail::invalid("The secret's name is not valid."))
    }
}

/// Common shapes of a credential, and any unbroken run that no sentence holds. A few fixed
/// shapes, so the core takes no regex engine for them (D102).
fn looks_like_a_value(text: &str) -> bool {
    let has = |start: &str, least: usize, is_part: fn(char) -> bool| {
        text.match_indices(start).any(|(at, _)| {
            text[at + start.len()..]
                .chars()
                .take_while(|c| is_part(*c))
                .count()
                >= least
        })
    };
    let is_letter = |c: char| c.is_ascii_alphanumeric();
    ["ghp_", "gho_", "ghu_", "ghs_", "ghr_"]
        .iter()
        .any(|s| has(s, 16, is_letter))
        || has("sk-", 16, |c| {
            c.is_ascii_alphanumeric() || c == '_' || c == '-'
        })
        || has("AKIA", 12, |c| c.is_ascii_uppercase() || c.is_ascii_digit())
        || text
            .split(|c: char| !(c.is_ascii_alphanumeric() || "+/_-".contains(c)))
            .any(|run| run.len() >= 32)
}

/// A new text hides nothing, and a sentence holds no value. One that was stored before this was checked stays as it is, or
/// the secret could not be changed any more: it is shown with its hidden characters visible.
fn check_words(what: &str, text: &str, is_stored: bool) -> Result<(), Fail> {
    if is_stored {
        return Ok(());
    }
    if text.chars().any(is_hidden) {
        return Err(Fail::invalid(format!(
            "The {what} holds hidden characters, or blanks other than a space."
        )));
    }
    if looks_like_a_value(text) {
        return Err(Fail::invalid(format!(
            "The {what} looks like it holds a secret value, or has a word of 32 or more characters. Leave any value out."
        )));
    }
    Ok(())
}

/// A bare name, or an absolute path without `..` and without blanks.
fn is_program(text: &str) -> bool {
    if text.starts_with('/') {
        return !text.ends_with('/')
            && !climbs(text)
            && !text.contains(' ')
            && !text.chars().any(is_hidden);
    }
    text.starts_with(|c: char| c.is_ascii_alphanumeric())
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c))
}

/// `old`: the secret as it is stored, when this is a change.
pub fn check(meta: &Meta, old: Option<&Meta>) -> Result<(), Fail> {
    check_name(&meta.name, &meta.base)?;
    one_line("description", &meta.description, DESCRIPTION_MAX)?;
    let is_old = old.is_some_and(|o| o.description == meta.description);
    check_words("description", &meta.description, is_old)?;
    if old.is_none() {
        check_folder(&meta.home)?;
    }
    if meta.rules.len() > RULES_MAX {
        return Err(Fail::invalid(format!(
            "A secret has at most {RULES_MAX} rules."
        )));
    }
    for r in &meta.rules {
        one_line("rule", &r.text, RULE_MAX)?;
        let is_old = old.is_some_and(|o| o.rules.iter().any(|x| x.text == r.text));
        check_words("rule", &r.text, is_old)?;
    }
    if meta.programs.len() > PROGRAMS_MAX {
        return Err(Fail::invalid(format!(
            "A secret lists at most {PROGRAMS_MAX} programs."
        )));
    }
    for p in &meta.programs {
        one_line("program", p, PROGRAM_MAX)?;
        let is_old = old.is_some_and(|o| o.programs.contains(p));
        if !is_old && !is_program(p) {
            return Err(Fail::invalid(
                "A program is a bare name such as psql, or an absolute path without spaces.",
            ));
        }
    }
    Ok(())
}

pub fn check_value(value: &[u8]) -> Result<(), Fail> {
    if value.is_empty() {
        return Err(Fail::invalid("The value is empty."));
    }
    if value.len() > VALUE_MAX {
        return Err(Fail::invalid("The value is too long."));
    }
    if value.contains(&0) || std::str::from_utf8(value).is_err() {
        return Err(Fail::invalid("The value must be plain text."));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Level, Who};

    fn meta() -> Meta {
        let rule = |id, kind| Rule {
            id,
            kind,
            text: format!("rule {id}"),
            by: Who::Person,
            at: 0,
        };
        Meta {
            name: "DB_a1b2c3".into(),
            base: "DB".into(),
            description: "d".into(),
            home: "/a/foo".into(),
            created_at: 0,
            by: Who::Person,
            described_by: Who::Person,
            level: Level::Session,
            rules: vec![rule(1, RuleKind::Block), rule(2, RuleKind::Ask)],
            programs: vec!["psql".into()],
        }
    }
    fn at(root: &str, main: Option<&str>) -> Workspace {
        Workspace {
            root: root.into(),
            main_root: main.map(Into::into),
        }
    }

    #[test]
    fn where_a_secret_is_usable() {
        let m = meta();
        assert!(is_usable(&m, &[], &at("/a/foo/sub", None)));
        assert!(!is_usable(&m, &[], &at("/a/foobar", None)));
        let g = |key: &str, kind, name: &str| Grant {
            name: name.into(),
            key: key.into(),
            kind,
            at: 0,
        };
        assert!(is_usable(
            &m,
            &[g("/b", GrantKind::Path, "DB_a1b2c3")],
            &at("/b/c", None)
        ));
        assert!(!is_usable(
            &m,
            &[g("/b", GrantKind::Path, "OTHER_a1b2c3")],
            &at("/b/c", None)
        ));
        assert!(is_usable(
            &m,
            &[g("/r", GrantKind::Repo, "DB_a1b2c3")],
            &at("/wt", Some("/r"))
        ));
        assert!(!is_usable(
            &m,
            &[g("/r", GrantKind::Repo, "DB_a1b2c3")],
            &at("/r", None)
        ));
    }

    type Edit = fn(&mut Meta);

    #[test]
    fn what_protects_less_is_looser() {
        let cases: [(Edit, bool); 12] = [
            (|m| m.level = Level::Open, true),
            (|m| m.level = Level::Always, false),
            (|m| m.rules.clear(), true),
            (|m| m.rules[0].kind = RuleKind::Ask, true),
            (|m| m.rules[1].kind = RuleKind::Block, false),
            (|m| m.rules[0].text = "x".into(), true),
            (
                |m| {
                    m.rules.push(Rule {
                        id: 3,
                        kind: RuleKind::Ask,
                        text: "n".into(),
                        by: Who::Agent,
                        at: 0,
                    });
                },
                false,
            ),
            (|m| m.programs.clear(), true),
            (|m| m.programs.push("sh".into()), true),
            (|m| m.programs = vec!["curl".into()], true),
            (|m| m.description = "x".into(), false),
            (|_| {}, false),
        ];
        for (i, (edit, looser)) in cases.into_iter().enumerate() {
            let mut new = meta();
            edit(&mut new);
            assert_eq!(is_looser(&meta(), &new), looser, "case {i}");
        }
        let mut free = meta();
        free.programs.clear();
        assert!(
            !is_looser(&free, &meta()),
            "a first program list is stricter"
        );
    }

    #[test]
    fn bad_fields_are_refused() {
        assert!(check(&meta(), None).is_ok());
        let bad: [Edit; 8] = [
            |m| m.name = "DB_A1B2C3".into(),
            |m| m.name = "OTHER_a1b2c3".into(),
            |m| m.description = "a\nb".into(),
            |m| m.description = "x".repeat(161),
            |m| m.home = "rel".into(),
            |m| m.programs = vec!["./psql".into()],
            |m| m.programs = vec![" psql".into()],
            |m| {
                m.rules = (0..9)
                    .map(|id| Rule {
                        id,
                        kind: RuleKind::Ask,
                        text: "t".into(),
                        by: Who::Agent,
                        at: 0,
                    })
                    .collect();
            },
        ];
        for (i, edit) in bad.into_iter().enumerate() {
            let mut m = meta();
            edit(&mut m);
            assert!(check(&m, None).is_err(), "case {i}");
        }
        assert!(check_value("pässword".as_bytes()).is_ok());
    }

    #[test]
    fn a_refused_value_is_not_in_the_error() {
        const FAKE: &str = "made-up-value";
        let long = FAKE.repeat(VALUE_MAX / FAKE.len() + 1);
        for bad in [
            b"".to_vec(),
            format!("{FAKE}\0").into_bytes(),
            [FAKE.as_bytes(), &[0xff]].concat(),
            long.into_bytes(),
        ] {
            let fail = check_value(&bad).unwrap_err();
            assert!(!fail.message.contains("made-up"), "{}", fail.message);
        }
    }

    #[test]
    fn a_text_that_looks_like_a_value_is_refused_unless_it_is_stored() {
        let hex = "0123456789abcdef".repeat(2);
        for bad in [
            "ghp_0123456789abcdef".to_owned(),
            "x (gho_0123456789ABCDEF)".to_owned(),
            "sk-made_up-0123456789".to_owned(),
            "AKIA0123456789AB".to_owned(),
            format!("key {hex}."),
        ] {
            for of_rule in [false, true] {
                let mut m = meta();
                if of_rule {
                    m.rules[0].text.clone_from(&bad);
                } else {
                    m.description.clone_from(&bad);
                }
                let fail = check(&m, None).expect_err(&bad);
                assert!(!fail.message.contains(&bad), "{}", fail.message);
                assert!(check(&m, Some(&m)).is_ok(), "a stored one stays: {bad}");
            }
        }
        for ok in [
            "ghp_0123456789abcde",
            "ghx_0123456789abcdef",
            "sk-0123456789abcde",
            "AKIA0123456789A",
            &hex[1..],
            "GitHub token with repo scope for the plugins-monorepo",
        ] {
            let mut m = meta();
            m.description = ok.into();
            assert!(check(&m, None).is_ok(), "{ok}");
        }
    }

    #[test]
    fn a_program_is_a_bare_name_or_an_absolute_path() {
        for bad in [
            "",
            "./psql",
            "-psql",
            "a b",
            "a;b",
            "$x",
            "caf\u{e9}",
            "/",
            "/opt/bin/",
            "/opt/my app/x",
            "/opt/../x",
            "/opt/\u{200b}x",
        ] {
            let mut m = meta();
            m.programs = vec![bad.into()];
            assert!(check(&m, None).is_err(), "{bad:?}");
            assert!(
                bad.is_empty() || check(&m, Some(&m)).is_ok(),
                "stored: {bad:?}"
            );
        }
        for ok in [
            "psql",
            "g++",
            "python3.12",
            "/opt/bin/x",
            "/opt/caf\u{e9}/x",
        ] {
            let mut m = meta();
            m.programs = vec![ok.into()];
            assert!(check(&m, None).is_ok(), "{ok:?}");
        }
    }
}
