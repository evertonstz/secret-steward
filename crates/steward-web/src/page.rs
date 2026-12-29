//! The page's files, carried inside the signed program: nothing is read from disk at run time, so nothing the user can
//! write changes what the page is. The list is written by hand (a build script is not allowed outside `steward-mac`);
//! the step that builds the WebAssembly bundle writes it with fixed file names.

use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use sha2::{Digest, Sha256};

/// Trunk's build with fixed names (`filehash = false`): a new bundle with another file changes this list.
pub(crate) const FILES: &[(&str, &[u8])] = &[
    ("index.html", include_bytes!("../page/index.html")),
    (
        "steward-web-ui.js",
        include_bytes!("../page/steward-web-ui.js"),
    ),
    (
        "steward-web-ui_bg.wasm",
        include_bytes!("../page/steward-web-ui_bg.wasm"),
    ),
    ("tokens.css", include_bytes!("../page/tokens.css")),
    ("base.css", include_bytes!("../page/base.css")),
    ("questions.css", include_bytes!("../page/questions.css")),
    (
        "question_card.css",
        include_bytes!("../page/question_card.css"),
    ),
    ("sheet_view.css", include_bytes!("../page/sheet_view.css")),
    ("facts_list.css", include_bytes!("../page/facts_list.css")),
    ("parts_view.css", include_bytes!("../page/parts_view.css")),
    (
        "answer_buttons.css",
        include_bytes!("../page/answer_buttons.css"),
    ),
    ("pair_panel.css", include_bytes!("../page/pair_panel.css")),
    ("button.css", include_bytes!("../page/button.css")),
];

pub(crate) fn file(name: &str) -> Option<(&'static [u8], &'static str)> {
    let (_, bytes) = FILES.iter().find(|(n, _)| *n == name)?;
    let mime = match name.rsplit_once('.').map(|(_, ext)| ext) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript",
        Some("wasm") => "application/wasm",
        Some("css") => "text/css",
        Some("svg") => "image/svg+xml",
        _ => "application/octet-stream",
    };
    Some((bytes, mime))
}

/// The policy for every response. Inline scripts are allowed by their hash only, never with `unsafe-inline`.
pub(crate) fn policy() -> String {
    let index = file("index.html").map_or("", |(b, _)| std::str::from_utf8(b).unwrap_or(""));
    let hashes = inline_hashes(index);
    format!(
        "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'{hashes}; style-src 'self'; img-src 'self'; \
         connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
    )
}

/// `'sha256-…'` of the body of each inline `<script>`, each with a space before it. The input is our own file, embedded
/// at build time, not text of others; an HTML parser (`html5ever`, `scraper`) would be a large dependency for finding
/// the start-up script that Trunk writes. A script it misses gets no hash and so does not run: it fails closed.
pub fn inline_hashes(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some(start) = rest.find("<script") {
        let after = &rest[start..];
        let Some(close) = after.find('>') else { break };
        let tag = &after[..close];
        let body_at = close + 1;
        let Some(end) = after[body_at..].find("</script>") else {
            break;
        };
        let body = &after[body_at..body_at + end];
        if !tag.contains("src=") && !body.trim().is_empty() {
            out.push_str(" 'sha256-");
            out.push_str(&B64.encode(Sha256::digest(body.as_bytes())));
            out.push('\'');
        }
        rest = &after[body_at + end..];
    }
    out
}
