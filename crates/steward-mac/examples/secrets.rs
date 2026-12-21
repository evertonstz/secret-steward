//! The window with the secrets, with made-up ones. A press only prints what it would ask the helper.
#![allow(clippy::print_stdout, clippy::unwrap_used)]

#[cfg(target_os = "macos")]
const SECRETS: &str = r#"[
  { "name": "SHOP_DB_URL_a1b2c3", "base": "SHOP_DB_URL", "description": "Shop database, read replica", "home": "/Users/me/shop",
    "createdAt": 1, "by": "agent", "describedBy": "agent", "level": "session", "programs": ["psql"], "locks": ["mac"],
    "rules": [{ "id": 1, "kind": "block", "text": "No writes of any kind.", "by": "agent", "at": 1 },
              { "id": 2, "kind": "ask", "text": "Reads of customer names need my OK.", "by": "person", "at": 1 }] },
  { "name": "GITHUB_TOKEN_x7k2p9", "base": "GITHUB_TOKEN", "description": "אבג: repo scope, for gh", "home": "/Users/me/shop",
    "createdAt": 1, "by": "person", "describedBy": "person", "level": "open", "locks": ["mac"] },
  { "name": "PROD_DEPLOY_KEY_q1w2e3", "base": "PROD_DEPLOY_KEY", "description": "Deploys the shop", "home": "/Users/me/deploy",
    "createdAt": 1, "by": "person", "describedBy": "person", "level": "always", "locks": ["mac"] }
]"#;

#[cfg(target_os = "macos")]
fn main() {
    use steward_core::model::{CheckersView, Grant, GrantKind, OutsideView};
    extern "C" fn locked() {}
    let grant = Grant {
        name: "SHOP_DB_URL_a1b2c3".into(),
        key: "/Users/me/reports".into(),
        kind: GrantKind::Path,
        at: 1,
    };
    let checkers = CheckersView {
        jev: false,
        programs: vec![OutsideView {
            name: "mine".into(),
            path: "/opt/tools/check-sql".into(),
            is_trusted: false,
        }],
    };
    let secrets: Vec<_> = serde_json::from_str(SECRETS).unwrap();
    let act = |request: String| println!("{request}");
    steward_mac::show_secrets(&secrets, &[grant], &checkers, None, true, act);
    steward_mac::run_windows(locked);
}

#[cfg(not(target_os = "macos"))]
fn main() {}
