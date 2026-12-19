//! Asks for a made-up value as the terminal of an `add` does, and says only how long it was.
#![allow(clippy::print_stdout, clippy::unwrap_used)]

fn main() {
    println!("\n  Type something made up. Paste works, Enter ends it.\n");
    let value = secret_steward::typing::read("  Value: ").unwrap();
    println!("\n  {} characters arrived.\n", value.chars().count());
}
