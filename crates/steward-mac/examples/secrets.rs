//! The window with the secrets, with made-up ones. A press only prints what it would ask the helper.
#![allow(clippy::print_stdout)]

const STATE: &str = r#"{
  "secrets": [
    { "name": "SHOP_DB_URL_a1b2c3", "description": "Shop database, read replica", "home": "/Users/me/shop", "describedBy": "agent", "level": "session",
      "rules": [{ "id": 1, "kind": "block", "text": "No writes of any kind.", "by": "agent" }, { "id": 2, "kind": "ask", "text": "Reads of customer names need my OK.", "by": "person" }],
      "programs": ["psql"] },
    { "name": "GITHUB_TOKEN_x7k2p9", "description": "Repo scope, for gh", "home": "/Users/me/shop", "describedBy": "person", "level": "open", "rules": [], "programs": [] },
    { "name": "PROD_DEPLOY_KEY_q1w2e3", "description": "Deploys the shop", "home": "/Users/me/deploy", "describedBy": "person", "level": "always", "rules": [], "programs": [] }
  ],
  "grants": [{ "name": "SHOP_DB_URL_a1b2c3", "key": "/Users/me/reports", "kind": "path" }],
  "checkers": { "jev": false, "programs": [{ "name": "mine", "path": "/opt/tools/check-sql", "isTrusted": false }] },
  "message": null
}"#;

#[cfg(target_os = "macos")]
fn main() {
    extern "C" fn locked() {}
    steward_mac::show_secrets(STATE, true, |request| println!("{request}"));
    steward_mac::run_windows(locked);
}

#[cfg(not(target_os = "macos"))]
fn main() {
    println!("{STATE}");
}
