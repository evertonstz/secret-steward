//! Tells whether Homebrew has a newer version that waits for `secret-steward setup`. Without the network: Homebrew
//! looks for releases. Nothing of that folder is run, since any program of the user can write there.

use std::path::Path;

use crate::{host::Host, looking::read_file};

/// A plugin manifest is far smaller.
const MANIFEST_MAX: u64 = 64 * 1024;

/// Three plain numbers. Only these leave this file, never text of the folder.
type Version = [u32; 3];

fn parse(text: &str) -> Option<Version> {
    let mut parts = text.split('.');
    let mut next = || {
        parts
            .next()
            .filter(|p| p.bytes().all(|b| b.is_ascii_digit()))?
            .parse()
            .ok()
    };
    let version = [next()?, next()?, next()?];
    parts.next().is_none().then_some(version)
}

/// The version in the manifest of the plugin that comes with the program.
fn version_in(manifest: &Path) -> Option<Version> {
    let text = read_file(manifest, MANIFEST_MAX)?;
    let manifest: serde_json::Value = serde_json::from_slice(&text).ok()?;
    parse(manifest["version"].as_str()?)
}

/// The downloaded version, when it is newer than `installed`.
pub fn ready(host: &dyn Host, installed: &str) -> Option<String> {
    let installed = parse(installed)?;
    host.downloaded()
        .iter()
        .filter_map(|m| version_in(m))
        .max()
        .filter(|v| *v > installed)
        .map(|[a, b, c]| format!("{a}.{b}.{c}"))
}
