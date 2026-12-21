//! What the window with the secrets is told. A text is there as it may be drawn, with hidden characters made visible. Where
//! a request needs it back, or the person edits it, the text itself is there too: saving must change nothing else.

use serde::Serialize;
use steward_core::{
    model::{CheckersView, Grant, GrantKind, Level, RuleKind, View, Who},
    sheet::one_line,
};

#[derive(Serialize)]
struct State<'a> {
    secrets: Vec<Stored<'a>>,
    grants: Vec<Folder<'a>>,
    checkers: Checkers,
    message: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Stored<'a> {
    name: &'a str,
    level: Level,
    description: &'a str,
    described_by: Who,
    programs: &'a [String],
    rules: Vec<Rule>,
    shown: Texts,
}

/// The texts of a secret as they may be drawn.
#[derive(Serialize)]
struct Texts {
    description: String,
    programs: String,
    home: String,
}

#[derive(Serialize)]
struct Rule {
    id: u32,
    kind: RuleKind,
    text: String,
    by: Who,
}

/// `key` goes back in a request, `shown` is drawn.
#[derive(Serialize)]
struct Folder<'a> {
    name: &'a str,
    key: &'a str,
    kind: GrantKind,
    shown: String,
}

#[derive(Serialize)]
struct Checkers {
    jev: bool,
    programs: Vec<Outside>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Outside {
    name: String,
    path: String,
    is_trusted: bool,
}

pub fn state(
    secrets: &[View],
    grants: &[Grant],
    checkers: &CheckersView,
    message: Option<&str>,
) -> Option<Vec<u8>> {
    let secrets = secrets.iter().map(|View { meta, .. }| Stored {
        name: &meta.name,
        level: meta.level,
        description: &meta.description,
        described_by: meta.described_by,
        programs: &meta.programs,
        rules: meta
            .rules
            .iter()
            .map(|r| Rule {
                id: r.id,
                kind: r.kind,
                text: one_line(&r.text),
                by: r.by,
            })
            .collect(),
        shown: Texts {
            description: one_line(&meta.description),
            programs: one_line(&meta.programs.join(", ")),
            home: one_line(&meta.home),
        },
    });
    let grants = grants.iter().map(|g| Folder {
        name: &g.name,
        key: &g.key,
        kind: g.kind,
        shown: one_line(&g.key),
    });
    let programs = checkers.programs.iter().map(|p| Outside {
        name: p.name.clone(),
        path: one_line(&p.path),
        is_trusted: p.is_trusted,
    });
    serde_json::to_vec(&State {
        secrets: secrets.collect(),
        grants: grants.collect(),
        checkers: Checkers {
            jev: checkers.jev,
            programs: programs.collect(),
        },
        message: message.map(one_line),
    })
    .ok()
}
