//! Asks for made-up text as the terminal of an `add` does, then as setup asks for a new passphrase. Says only how long
//! each one was.
#![allow(clippy::print_stdout, clippy::unwrap_used)]

use secret_steward::typing::read;

fn main() {
    println!(
        "\n  \x1b[1;36mSHOP_API_TOKEN_a1b2c3\x1b[0m\n  \x1b[2mA made-up token\x1b[0m\n\n  Paste works. \x1b[32mEnter\x1b[0m stores it, \x1b[31mCtrl-C\x1b[0m cancels.\n"
    );
    let value = read("  Value: ", 1).unwrap();
    println!("\n  And a new passphrase, at least 16 characters:\n");
    let passphrase = read("  New passphrase: ", 16).unwrap();
    println!(
        "\n  {} and {} characters arrived. Nothing was stored.\n",
        value.chars().count(),
        passphrase.chars().count()
    );
}
