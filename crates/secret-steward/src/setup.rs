//! Signs the program with the user's own key and installs it, with its plugin, where only an administrator can write
//! (D37, D49, D53).

use std::{
    env,
    fs::{self, OpenOptions},
    io::{self, IsTerminal as _, Read as _, Write as _},
    os::unix::fs::OpenOptionsExt as _,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

use anyhow::{Context as _, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest as _, Sha256};

use base16ct::lower;
use steward_run::quote;

use crate::{
    agent,
    host::Host,
    macho,
    signing::{self, Identity, PASSPHRASE_MIN},
    typing,
};

pub const INSTALLED: &str = "/Library/Application Support/secret-steward";
const CLAUDE: &str = "/Library/Application Support/ClaudeCode";
const DROP_IN: &str = "managed-settings.d/50-secret-steward.json";
const IDENTIFIER: &str = "sh.secret-steward.helper";
const PLUGIN_ID: &str = "secret-steward@secret-steward";
const PLAN_TIME: Duration = Duration::from_secs(10);

#[derive(Debug, clap::Args)]
pub struct Options {
    /// Choose a new passphrase. Every stored secret must be typed again
    #[arg(long)]
    new_passphrase: bool,
    /// The folder with `plugin/` and `.claude-plugin/marketplace.json`, when not installed by Homebrew
    #[arg(long, hide = true)]
    share: Option<PathBuf>,
}

/// What is kept between setups. Neither part helps to guess the passphrase faster than the signed program itself does.
#[derive(Debug, Serialize, Deserialize)]
struct Signing {
    salt: String,
    certificate: String,
}

pub fn run(host: &dyn Host, options: &Options) -> Result<()> {
    ensure!(
        io::stdin().is_terminal(),
        "run this in a terminal: it asks for your passphrase"
    );
    // As root every file written here would go through folders that other programs can prepare with links.
    ensure!(
        !is_root()?,
        "run this without sudo: it asks for the Mac password itself"
    );
    let me = user_id()?;
    ensure!(
        is_ours(Path::new(INSTALLED), &me),
        "another user of this Mac set secret-steward up. One user of a Mac can use it: if you replace the program, the secrets of the other user no longer open. To take it over, run secret-steward uninstall first"
    );
    let program = env::current_exe()?.canonicalize()?;
    let share = share_dir(&program, options.share.as_deref())?;
    println!(
        "secret-steward {}\n\nThis signs the program with a key made from your passphrase, then installs it and\nits Claude Code plugin in a folder that only an administrator can change:\n  {INSTALLED}\n",
        agent::VERSION
    );
    let identity = ask_identity(host, options.new_passphrase)?;
    let stage = tempfile::Builder::new()
        .prefix("secret-steward-")
        .tempdir()?;
    scrub_on_signal(stage.path())?;
    let keep_guard =
        has_other_policy(Path::new(CLAUDE)) || is_mdm_managed() || !is_personal(plan(host));
    let files = files(&program, &share, &identity, stage.path(), &me, keep_guard)?;
    println!("Signed.\n\n{}", about_claude(keep_guard));
    if is_mdm_managed() {
        println!("{MDM_NOTE}");
    }
    let script = install_script(
        &files,
        &signature_check(&sha1_of(&identity.certificate_pem)?)?,
    )?;

    println!("\nInstalling needs your Mac password (sudo).");
    ensure!(as_root(&script)?, "nothing was installed");
    end_agent(host);
    check_installed(host)?;
    permit_store(host);
    println!(
        "\nDone. Restart Claude Code, or run /reload-plugins in it. Then add a secret with /secret add."
    );
    Ok(())
}

fn user_id() -> Result<String> {
    let id = Command::new("/usr/bin/id").arg("-u").output()?;
    let id = String::from_utf8(id.stdout)?.trim().to_owned();
    ensure!(!id.is_empty(), "macOS did not say who you are");
    Ok(id)
}

fn is_root() -> Result<bool> {
    Ok(user_id()? == "0")
}

/// Whether nobody else set up what is installed. The program is signed with the key of one person, and another signature
/// shuts that person's store. Versions before 0.7.2 did not write the owner down.
fn is_ours(installed: &Path, me: &str) -> bool {
    match fs::read_to_string(installed.join(OWNER)) {
        Ok(owner) => owner.trim() == me,
        Err(e) => e.kind() == io::ErrorKind::NotFound,
    }
}

fn as_root(script: &str) -> Result<bool> {
    let done = Command::new("/usr/bin/sudo")
        // `-k`: this password is for this command alone. Kept, it would serve any program of this terminal for minutes.
        .args(["-k", "-p", "Mac password: ", "/bin/sh", "-c", script])
        .status()?;
    Ok(done.success())
}

/// The agent may be an earlier version, and holds open values.
fn end_agent(host: &dyn Host) {
    if !agent::end(&host.data_dir()) {
        println!(
            "\nThe earlier background program is still running. Until you log out, secrets may not work."
        );
    }
}

pub fn uninstall(host: &dyn Host) -> Result<()> {
    println!(
        "Removing the program and its plugin needs your Mac password (sudo). Your secrets stay in your Keychain, and the\nlog in ~/Library/Application Support/secret-steward. The guide says how to delete them too."
    );
    let script = format!("rm -f '{CLAUDE}/{DROP_IN}' && rm -r '{INSTALLED}'");
    ensure!(as_root(&script)?, "nothing was removed");
    // Last: until the program is gone, a command can start a new agent.
    end_agent(host);
    Ok(())
}

/// Homebrew puts the plugin in `share/secret-steward` beside `bin`.
fn share_dir(program: &Path, given: Option<&Path>) -> Result<PathBuf> {
    let dir = match given {
        Some(d) => d.canonicalize()?,
        None => program
            .parent()
            .and_then(Path::parent)
            .map(|p| p.join("share/secret-steward"))
            .context("the program has no folder")?,
    };
    ensure!(
        dir.join("plugin/.claude-plugin/plugin.json").is_file(),
        "the plugin was not found in {}; install with Homebrew",
        dir.display()
    );
    Ok(dir)
}

fn ask_identity(host: &dyn Host, is_new: bool) -> Result<Identity> {
    let dir = host.data_dir();
    agent::private_dir(&dir)?;
    let file = dir.join("signing.json");
    let known: Option<Signing> = if is_new {
        None
    } else {
        fs::read(&file)
            .ok()
            .map(|b| serde_json::from_slice(&b))
            .transpose()?
    };
    if let Some(known) = known {
        let salt = lower::decode_vec(&known.salt)
            .ok()
            .context("signing.json is damaged")?;
        for _ in 0..3 {
            let pass = typing::read("Passphrase: ", 1)?;
            println!("Working...");
            match signing::identity(&pass, &salt) {
                Ok(id) if id.fingerprint() == known.certificate => return Ok(id),
                _ => println!("That is not the passphrase of the last setup."),
            }
        }
        bail!(
            "the passphrase did not match. If it is lost, run: secret-steward setup --new-passphrase (every secret must be typed again)"
        );
    }
    confirm_new_store(host.store_exists(), |prompt| {
        let mut line = String::new();
        print!("{prompt}");
        io::stdout().flush()?;
        io::stdin().read_line(&mut line)?;
        Ok(line)
    })?;
    println!(
        "Choose a passphrase of at least {PASSPHRASE_MIN} characters, best four or more random words.\nIt is not stored anywhere. Keep it in your password manager: you type it again after every update,\nand without it every secret must be typed again.\n"
    );
    let pass = loop {
        let one = typing::read("New passphrase: ", PASSPHRASE_MIN)?;
        if one.chars().count() < PASSPHRASE_MIN {
            println!("That is too short.");
            continue;
        }
        let two = typing::read("Again: ", 1)?;
        if one == two {
            break one;
        }
        println!("The two are different.");
    };
    println!("Working...");
    let mut salt = [0; 16];
    getrandom::fill(&mut salt).map_err(|e| anyhow::anyhow!("{e}"))?;
    let identity = signing::identity(&pass, &salt)?;
    write_private(
        &file,
        &serde_json::to_vec(&Signing {
            salt: lower::encode_string(&salt),
            certificate: identity.fingerprint(),
        })?,
    )?;
    Ok(identity)
}

/// A new passphrase makes a new signing key, and the Keychain item of the old one opens only for the old key: whatever
/// is stored becomes unreadable. When an item is there already, the person must type `yes` first. Reached also when
/// `signing.json` was lost, which looks like a first setup.
fn confirm_new_store(
    store_exists: bool,
    mut ask: impl FnMut(&str) -> io::Result<String>,
) -> Result<()> {
    if !store_exists {
        return Ok(());
    }
    println!(
        "Secrets are stored already (or the Keychain would not say). A new passphrase makes a new key, and the\nstored secrets can no longer be read with it: every one must be typed again.\nIf you only lost the file signing.json or the passphrase, stop here and look for them first.\n"
    );
    let answer = ask("Type yes to replace the old store, anything else to stop: ")?;
    ensure!(answer.trim() == "yes", "nothing was changed");
    Ok(())
}

fn write_private(file: &Path, bytes: &[u8]) -> io::Result<()> {
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(file)?
        .write_all(bytes)
}

fn tool(program: &str, args: &[&str]) -> Result<()> {
    let out = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()?;
    ensure!(
        out.status.success(),
        "{program} failed: {}",
        String::from_utf8_lossy(&out.stderr).trim()
    );
    Ok(())
}

/// Runs `program` with `input` on its standard input and returns what it printed.
fn feed(program: &str, args: &[&str], input: &[u8]) -> Result<Vec<u8>> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    // A program that stopped reading closes the pipe; its exit status tells why.
    let _ = child
        .stdin
        .take()
        .context("no pipe to the program")?
        .write_all(input);
    let out = child.wait_with_output()?;
    ensure!(
        out.status.success() && out.stderr.is_empty(),
        "{program} failed: {}",
        String::from_utf8_lossy(&out.stderr).trim()
    );
    Ok(out.stdout)
}

/// Takes away the throwaway keychain, which holds the key. Never fails: it also runs when something else already did.
fn scrub_keychain(dir: &Path) {
    let keychain = dir.join(KEYCHAIN);
    if let Some(k) = keychain.to_str() {
        let _ = tool("/usr/bin/security", &["delete-keychain", k]);
    }
    let _ = fs::remove_file(&keychain);
}

/// Everything signing leaves behind: the keychain, then the folder it is in.
fn scrub(dir: &Path) {
    scrub_keychain(dir);
    let _ = fs::remove_dir_all(dir);
}

/// Ends the program on Ctrl-C, a termination or a closed terminal, after `scrub` of `dir`. Setup holds the key of the user's signing
/// identity for a while, and a program that is killed runs no destructors.
fn scrub_on_signal(dir: &Path) -> Result<()> {
    use signal_hook::{
        consts::{SIGHUP, SIGINT, SIGTERM},
        iterator::Signals,
    };
    let dir = dir.to_owned();
    let mut signals = Signals::new([SIGHUP, SIGINT, SIGTERM])?;
    std::thread::spawn(move || {
        if let Some(signal) = signals.forever().next() {
            scrub(&dir);
            std::process::exit(128 + signal);
        }
    });
    Ok(())
}

const KEYCHAIN: &str = "signing.keychain-db";

/// The command `security -i` reads for the partition list. Its password is typed on standard input and never in an
/// argument list, where `ps` shows it to every program of the user.
fn partition_list_command(keychain: &str, password: &str) -> Result<String> {
    ensure!(
        !keychain.contains(['"', '\\', '\n']),
        "the temporary folder has an unusual name"
    );
    Ok(format!(
        "set-key-partition-list -S apple-tool:,apple: -s -k {password} \"{keychain}\"\n"
    ))
}

/// Signs with a keychain that exists only for this moment and is never in the user's keychain list.
///
/// The key goes from memory into the keychain through the Security framework: no file holds it, and no password is in
/// any argument list. Whatever happens, the keychain is gone when this returns; an interrupt does the same through
/// `scrub_on_signal`.
#[cfg(target_os = "macos")]
fn sign(program: &Path, identity: &Identity, dir: &Path) -> Result<()> {
    let result = sign_with_keychain(program, identity, dir);
    scrub_keychain(dir);
    result
}

#[cfg(target_os = "macos")]
fn sign_with_keychain(program: &Path, identity: &Identity, dir: &Path) -> Result<()> {
    use security_framework::os::macos::{
        import_export::ImportOptions,
        keychain::{CreateOptions, SecKeychain},
    };
    let keychain = dir.join(KEYCHAIN);
    let k = keychain
        .to_str()
        .context("the temporary folder has an unusual name")?;
    let mut random = [0; 16];
    getrandom::fill(&mut random).map_err(|e| anyhow::anyhow!("{e}"))?;
    let password = zeroize::Zeroizing::new(lower::encode_string(&random));
    // A prompt from the Keychain is an error here, never a window.
    let _quiet = SecKeychain::disable_user_interaction()?;
    let created = CreateOptions::new().password(&password).create(&keychain)?;
    // Without an access list on the key: only this folder's keychain holds it, and `codesign` must not be asked about it.
    ImportOptions::new()
        .filename("key.pem")
        .no_access_control(true)
        .keychain(&created)
        .import(identity.key_pem.as_bytes())?;
    ImportOptions::new()
        .filename("certificate.pem")
        .keychain(&created)
        .import(identity.certificate_pem.as_bytes())?;
    drop(created);
    let command = zeroize::Zeroizing::new(partition_list_command(k, &password)?);
    feed("/usr/bin/security", &["-i"], command.as_bytes())?;
    let sha1 = sha1_of(&identity.certificate_pem)?;
    let p = program.to_string_lossy();
    tool(
        "/usr/bin/codesign",
        &[
            "--force",
            "--options",
            "runtime",
            "--timestamp=none",
            "--identifier",
            IDENTIFIER,
            "--keychain",
            k,
            "--sign",
            &sha1,
            &p,
        ],
    )?;
    tool("/usr/bin/codesign", &["--verify", "--strict", &p])
}

#[cfg(not(target_os = "macos"))]
fn sign(_: &Path, _: &Identity, _: &Path) -> Result<()> {
    bail!("only macOS can sign the program")
}

/// `codesign` finds a certificate by its SHA-1. The certificate is public; it still goes by a pipe, not a file.
fn sha1_of(certificate_pem: &str) -> Result<String> {
    let out = feed(
        "/usr/bin/openssl",
        &["x509", "-noout", "-fingerprint", "-sha1"],
        certificate_pem.as_bytes(),
    )?;
    let text = String::from_utf8_lossy(&out);
    let sha1: String = text
        .split('=')
        .nth(1)
        .unwrap_or_default()
        .chars()
        .filter(char::is_ascii_hexdigit)
        .collect();
    ensure!(sha1.len() == 40, "the certificate could not be read");
    Ok(sha1)
}

/// A file to install. Its hash is that of bytes this program held in memory, never of a file read again later: the folder
/// it comes from belongs to the user, and so to every program of the user.
#[derive(Debug)]
struct Item {
    from: PathBuf,
    to: String,
    is_program: bool,
    sha256: String,
}

impl Item {
    fn new(from: PathBuf, to: String, bytes: &[u8]) -> Self {
        Self {
            from,
            to,
            is_program: false,
            sha256: lower::encode_string(&Sha256::digest(bytes)),
        }
    }

    fn read(from: PathBuf, to: String) -> Result<Self> {
        let bytes = fs::read(&from).with_context(|| from.display().to_string())?;
        Ok(Self::new(from, to, &bytes))
    }
}

/// Signs the program and lists everything that is installed.
fn files(
    program: &Path,
    share: &Path,
    identity: &Identity,
    stage: &Path,
    owner: &str,
    keep_guard: bool,
) -> Result<Vec<Item>> {
    let original = fs::read(program)?;
    let to_sign = stage.join("secret-steward");
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o700)
        .open(&to_sign)?;
    file.write_all(&original)?;
    drop(file);
    sign(&to_sign, identity, stage)?;
    let signed = fs::read(&to_sign)?;
    ensure!(
        macho::is_same_program(&original, &signed),
        "the program changed while it was signed: another program wrote to its folder"
    );
    let mut items = vec![Item {
        is_program: true,
        ..Item::new(to_sign, PROGRAM.into(), &signed)
    }];
    // Not signed with the person's key, on purpose: it reads what others wrote, and must be no one the Keychain or the
    // agent's socket knows. What keeps it whole is the folder, which only root can write.
    let checker = [program.with_file_name(CHECKER), share.join(CHECKER)]
        .into_iter()
        .find(|p| p.is_file())
        .context("the checking program is missing: install the new version again")?;
    items.push(Item {
        is_program: true,
        ..Item::read(checker, format!("bin/{CHECKER}"))?
    });
    collect(&share.join("plugin"), "marketplace/plugin", &mut items)?;
    items.push(Item::read(
        share.join(".claude-plugin/marketplace.json"),
        "marketplace/.claude-plugin/marketplace.json".into(),
    )?);
    for (to, text) in [
        (SETTINGS, managed_settings(keep_guard)),
        (OWNER, format!("{owner}\n")),
    ] {
        let file = stage.join(to);
        fs::write(&file, &text)?;
        items.push(Item::new(file, to.into(), text.as_bytes()));
    }
    Ok(items)
}

/// Every file below `from`, with where it goes. Links and hidden build files are left out.
fn collect(from: &Path, to: &str, items: &mut Vec<Item>) -> Result<()> {
    let mut entries = fs::read_dir(from)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(fs::DirEntry::file_name);
    for e in entries {
        // A line break in a name would end the list of hashes in the script that runs as root.
        let name = e
            .file_name()
            .into_string()
            .ok()
            .filter(|n| !n.contains(char::is_control))
            .context("a plugin file has an unusual name")?;
        let kind = e.file_type()?;
        if matches!(
            name.as_str(),
            "tests" | "types" | "node_modules" | "tsconfig.json" | ".gitignore"
        ) {
            continue;
        }
        if kind.is_dir() {
            collect(&e.path(), &format!("{to}/{name}"), items)?;
        } else if kind.is_file() {
            items.push(Item::read(e.path(), format!("{to}/{name}"))?);
        }
    }
    Ok(())
}

const SETTINGS: &str = "managed-settings.json";
/// The user id of who set the program up.
const OWNER: &str = "owner";

/// What runs as root. It copies into a new folder that only root can read or write, checks every copy against the hashes
/// computed here and the program's signature, then opens the folder to readers and swaps it in. The swap is the last step:
/// when anything fails, the earlier version stays and the copies go. One of them could be a file that only root may read,
/// behind a link put there after the hashes were computed.
fn install_script(items: &[Item], check: &str) -> Result<String> {
    let new = quote(&format!("{INSTALLED}.new"))?;
    let installed = quote(INSTALLED)?;
    let old = quote(&format!("{INSTALLED}.old"))?;
    let mut s = format!(
        "set -eu; umask 077; export PATH=/usr/bin:/bin:/usr/sbin:/sbin; rm -rf {new}; trap 'cd /; rm -rf '{quoted} EXIT; trap 'exit 130' INT; mkdir {new}; cd {new}\n",
        quoted = quote(&new)?
    );
    let mut sums = String::new();
    for i in items {
        let dir = Path::new(&i.to)
            .parent()
            .and_then(Path::to_str)
            .unwrap_or_default();
        let to = quote(&i.to)?;
        s.push_str(&format!(
            "mkdir -p {}; cp {} {to}; chmod {} {to}\n",
            quote(&format!("./{dir}"))?,
            quote(&i.from.to_string_lossy())?,
            if i.is_program { "700" } else { "600" },
        ));
        sums.push_str(&format!("{}  {}\n", i.sha256, i.to));
    }
    s.push_str(&format!(
        "shasum -a 256 -c - >/dev/null <<'SUMS'\n{sums}SUMS\n{check}\n"
    ));
    let claude = quote(CLAUDE)?;
    let drop_in = quote(&format!("{CLAUDE}/{DROP_IN}"))?;
    s.push_str(&format!("chown -R root:wheel .; chmod -R go=u-w .\n(umask 022; mkdir -p {claude}/managed-settings.d; cp {SETTINGS} {drop_in}; chown root:wheel {drop_in}; chmod 644 {drop_in})\n"));
    s.push_str(&format!(
        "cd /; rm -rf {old}; if [ -e {installed} ]; then mv {installed} {old}; fi\nmv {new} {installed} || {{ mv {old} {installed}; exit 1; }}\nrm -rf {old}\n"
    ));
    Ok(s)
}

/// What root checks on its own copy: signed with the user's certificate, whole, and with no entitlement. An entitlement
/// can let other programs into its memory, and the comparison with the original leaves the signature out.
fn signature_check(certificate_sha1: &str) -> Result<String> {
    let requirement =
        format!("=identifier \"{IDENTIFIER}\" and certificate leaf = H\"{certificate_sha1}\"");
    Ok(format!(
        "codesign --verify --strict -R {} {PROGRAM}; test -z \"$(codesign -d --entitlements - --xml {PROGRAM} 2>/dev/null)\"",
        quote(&requirement)?
    ))
}

const PROGRAM: &str = "bin/secret-steward";
/// The program that asks one checker. It lies beside the helper.
const CHECKER: &str = "steward-checker";

/// Where setup put the helper.
pub fn program() -> PathBuf {
    Path::new(INSTALLED).join(PROGRAM)
}

/// Where setup put the checking program. Never found from the path this program was started by: that can be a link in a
/// folder of anybody, with another program beside it.
pub fn checker() -> PathBuf {
    Path::new(INSTALLED).join("bin").join(CHECKER)
}

/// Whether Claude Code already has managed settings from somebody else. Its built-in guard is on then, and stays on.
fn has_other_policy(claude: &Path) -> bool {
    let ours = claude.join(DROP_IN);
    let drop_ins = fs::read_dir(claude.join("managed-settings.d"))
        .into_iter()
        .flatten()
        .flatten()
        .any(|f| f.path() != ours);
    drop_ins
        || claude.join("managed-settings.json").exists()
        || claude.join("managed-mcp.json").exists()
}

/// Whether a company manages this Mac's Claude Code with a configuration profile. macOS keeps those here.
fn is_mdm_managed() -> bool {
    const PROFILE: &str = "com.anthropic.claudecode.plist";
    let base = Path::new("/Library/Managed Preferences");
    base.join(PROFILE).exists()
        || fs::read_dir(base)
            .into_iter()
            .flatten()
            .flatten()
            .any(|user| user.path().join(PROFILE).exists())
}

const MDM_NOTE: &str = "
A company profile manages Claude Code on this Mac, and Claude Code may then ignore the setting
above. If /secret is missing after a restart, type /status in Claude Code and ask your administrator.";

/// The plan of the person's Claude Code, as it says itself. Any program of the person can put another one in its place, so
/// it has to be signed by Anthropic, and nothing but the guard depends on the answer.
fn plan(host: &dyn Host) -> Option<String> {
    let home = host.home();
    let program = steward_check::claude::places(&home.to_string_lossy())
        .iter()
        .find_map(|p| fs::canonicalize(p).ok())?;
    let is_real = Command::new("/usr/bin/codesign")
        .args(["--verify", "-R", steward_check::claude::SIGNER])
        .arg(&program)
        .stderr(Stdio::null())
        .status()
        .ok()?
        .success();
    if !is_real {
        return None;
    }
    let mut command = steward_run::bare(&program, &home);
    command.args(["auth", "status"]);
    let status: serde_json::Value = serde_json::from_slice(&said(command, PLAN_TIME)?).ok()?;
    Some(status["subscriptionType"].as_str()?.to_owned())
}

/// What a program prints until `time` is over. A child that keeps the pipe does not hold this.
fn said(mut command: Command, time: Duration) -> Option<Vec<u8>> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut from = child.stdout.take()?;
    let (send, read) = mpsc::channel();
    thread::spawn(move || {
        let mut out = Vec::new();
        let _ = from.read_to_end(&mut out);
        let _ = send.send(out);
    });
    let out = read.recv_timeout(time).ok();
    if out.is_none() {
        let _ = child.kill();
    }
    let _ = child.wait();
    out
}

/// Claude Code's own guard is on for a Team or Enterprise login and off for these. What is not known counts as on.
fn is_personal(plan: Option<String>) -> bool {
    plan.is_some_and(|p| ["free", "pro", "max", "ultra"].contains(&p.as_str()))
}

/// What the person has to know before the Mac password.
fn about_claude(keep_guard: bool) -> String {
    let guard = if keep_guard {
        "Claude Code's built-in guard against other plugins is on too: they can do less."
    } else {
        "Claude Code's built-in guard against other plugins stays off, as it is for your personal plan.\nIf you or another user of this Mac moves to a Team or Enterprise plan, run setup again."
    };
    format!(
        "This also turns the plugin on in Claude Code, for every user of this Mac, with the file\n  {CLAUDE}/{DROP_IN}\nIt loads before all other plugins. A list of your own of plugins to load first or last\n(prependPlugins, appendPlugins) no longer counts.\n{guard}"
    )
}

/// Makes Claude Code load the plugin from the protected folder, before every plugin of the user.
fn managed_settings(keep_guard: bool) -> String {
    // Naming any plugin here replaces the default list, which holds only the guard. Where the guard was on it has to be
    // named. Where it was off, naming it would switch off parts of the user's own plugins.
    let first = if keep_guard {
        json!([PLUGIN_ID, "sec-default@builtin"])
    } else {
        json!([PLUGIN_ID])
    };
    let settings = json!({
        "extraKnownMarketplaces": { "secret-steward": { "source": { "source": "directory", "path": format!("{INSTALLED}/marketplace") } } },
        "enabledPlugins": { PLUGIN_ID: true },
        "prependPlugins": first,
    });
    format!("{settings:#}\n")
}

/// One request without fields to a program of ours. `None`: it is missing or gave no answer.
pub fn ask(mut program: Command, op: &str) -> Option<serde_json::Value> {
    let mut child = program
        .arg("call")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    // A program that ends early answers for itself below.
    let _ = child
        .stdin
        .take()?
        .write_all(json!({ "op": op }).to_string().as_bytes());
    let out = child.wait_with_output().ok()?;
    serde_json::from_slice(&out.stdout).ok()
}

fn check_installed(host: &dyn Host) -> Result<()> {
    let status =
        ask(host.installed(), "status").context("the installed program does not answer")?;
    ensure!(
        status["signed"] == true,
        "the installed program does not count as signed"
    );
    Ok(())
}

/// Whether this program can read the store. macOS may ask the person first, and this waits for the answer.
pub fn reads_store(program: Command) -> bool {
    ask(program, "list").is_some_and(|a| a["ok"] == true)
}

/// macOS gives access to the store per build, as the program has no Apple team. Asked here, while the person types
/// passwords anyway, and not in the middle of their work. Nothing proves who raised a box, so the text promises nothing
/// about it: it says when to expect one, and to refuse any other.
fn permit_store(host: &dyn Host) {
    if !host.store_exists() {
        return;
    }
    println!("{STORE_BOX}");
    println!(
        "{}",
        if reads_store(host.installed()) {
            "Your secrets are ready. From now until the next update, choose Deny (Negar) if such a box appears."
        } else {
            "Your secrets could not be opened. They are still stored. Run secret-steward setup again."
        }
    );
}

const STORE_BOX: &str = r#"
The new version now opens your stored secrets for the first time. For that, macOS may
show ONE box, now: "secret-steward wants to access key "secret-steward" in your keychain".
Type your Mac password and choose Always Allow (Permitir Sempre).

Another program can use the same name. If a second box appears, choose Deny (Negar).
Waiting..."#;

#[cfg(test)]
mod tests {
    use super::*;

    /// The script with its two folders inside `root`, run without root.
    fn run_script(items: &[Item], root: &Path) -> bool {
        let script = install_script(items, "true")
            .unwrap()
            .replace("/Library/Application Support", root.to_str().unwrap())
            .replace("chown -R root:wheel .;", "")
            .replace("chown root:wheel", "true");
        Command::new("/bin/sh")
            .args(["-c", &script])
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success()
    }

    #[test]
    fn the_script_installs_only_files_that_did_not_change() {
        use std::os::unix::fs::{PermissionsExt as _, symlink};
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        let dir = tempfile::tempdir().unwrap();
        let (from, to) = (dir.path().join("it's"), dir.path().join("a folder"));
        fs::create_dir(&from).unwrap();
        fs::create_dir(&to).unwrap();
        let (program, settings) = (from.join("program"), from.join("s.json"));
        fs::write(&program, "x").unwrap();
        fs::write(&settings, "{}").unwrap();
        let items = [
            Item {
                is_program: true,
                ..Item::read(program.clone(), "bin/secret-steward".into()).unwrap()
            },
            Item::read(settings, SETTINGS.into()).unwrap(),
        ];
        assert!(run_script(&items, &to), "the first time");
        assert!(run_script(&items, &to), "an update");
        let installed = to.join("secret-steward/bin/secret-steward");
        assert_eq!(fs::read_to_string(&installed).unwrap(), "x");
        assert_eq!(mode(&installed), 0o755);
        assert_eq!(mode(installed.parent().unwrap()), 0o755);
        let drop_in = to.join("ClaudeCode").join(DROP_IN);
        assert_eq!(fs::read_to_string(&drop_in).unwrap(), "{}");
        assert_eq!(mode(&drop_in), 0o644);

        // Changed after it was read, then replaced by a link to a file that only root could read.
        let private = dir.path().join("private");
        fs::write(&private, "not for others").unwrap();
        for is_link in [false, true] {
            fs::remove_file(&program).unwrap();
            if is_link {
                symlink(&private, &program).unwrap();
            } else {
                fs::write(&program, "evil").unwrap();
            }
            assert!(!run_script(&items, &to));
            assert_eq!(fs::read_to_string(&installed).unwrap(), "x");
            for left in ["secret-steward.new", "secret-steward.old"] {
                assert!(!to.join(left).exists(), "{left} stayed");
            }
        }
    }

    #[test]
    fn a_file_name_cannot_add_a_line_to_the_script() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("x\nSUMS\ntouch evil"), "").unwrap();
        assert!(collect(dir.path(), "p", &mut Vec::new()).is_err());
    }

    #[test]
    fn only_the_plugin_itself_is_installed() {
        let dir = tempfile::tempdir().unwrap();
        for f in [
            "hooks/a.ts",
            "tests/b.ts",
            ".claude-plugin/plugin.json",
            ".claude-plugin/types/c.ts",
            "tsconfig.json",
        ] {
            let f = dir.path().join(f);
            fs::create_dir_all(f.parent().unwrap()).unwrap();
            fs::write(f, "").unwrap();
        }
        let mut files = Vec::new();
        collect(dir.path(), "p", &mut files).unwrap();
        assert_eq!(
            files.iter().map(|f| f.to.as_str()).collect::<Vec<_>>(),
            ["p/.claude-plugin/plugin.json", "p/hooks/a.ts"]
        );
    }

    #[test]
    fn the_guard_stays_where_it_was_on() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!has_other_policy(dir.path()));
        fs::create_dir(dir.path().join("managed-settings.d")).unwrap();
        fs::write(dir.path().join(DROP_IN), "{}").unwrap();
        assert!(!has_other_policy(dir.path()), "our own file does not count");
        fs::write(dir.path().join("managed-settings.json"), "{}").unwrap();
        assert!(has_other_policy(dir.path()));
        assert!(managed_settings(true).contains("sec-default@builtin"));
        assert!(!managed_settings(false).contains("sec-default"));
    }

    #[test]
    fn the_guard_goes_only_for_a_plan_that_is_known_to_be_personal() {
        for plan in ["free", "pro", "max", "ultra"] {
            assert!(is_personal(Some(plan.into())), "{plan}");
        }
        for plan in [
            Some("team"),
            Some("enterprise"),
            Some("new"),
            Some(""),
            None,
        ] {
            assert!(!is_personal(plan.map(str::to_owned)), "{plan:?}");
        }
        assert!(about_claude(true).contains("is on too"));
        assert!(about_claude(false).contains("stays off"));
        for text in [about_claude(true), about_claude(false)] {
            assert!(text.contains("every user of this Mac") && text.contains(DROP_IN));
        }
    }

    #[test]
    fn a_program_that_never_ends_does_not_hold_setup() {
        let run = |script: &str| {
            let mut c = Command::new("/bin/sh");
            c.args(["-c", script]);
            said(c, Duration::from_millis(500))
        };
        assert_eq!(run("echo yes"), Some(b"yes\n".to_vec()));
        let began = std::time::Instant::now();
        assert_eq!(run("sleep 20 & echo yes"), None);
        assert_eq!(run("sleep 20"), None);
        assert!(began.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn another_user_does_not_replace_the_program() {
        let dir = tempfile::tempdir().unwrap();
        assert!(is_ours(dir.path(), "501"), "nothing is installed");
        fs::write(dir.path().join(OWNER), "501\n").unwrap();
        assert!(is_ours(dir.path(), "501"));
        assert!(!is_ours(dir.path(), "502"));
        assert!(!is_ours(dir.path(), "50"));
        fs::remove_file(dir.path().join(OWNER)).unwrap();
        fs::create_dir(dir.path().join(OWNER)).unwrap();
        assert!(
            !is_ours(dir.path(), "501"),
            "what cannot be read is not ours"
        );
    }

    fn test_identity() -> Identity {
        signing::identity("correct horse battery staple", b"salt-for-a-test!").unwrap()
    }

    /// Every file below `dir`, with its bytes.
    fn files_below(dir: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
        for e in fs::read_dir(dir).unwrap().flatten() {
            if e.file_type().unwrap().is_dir() {
                files_below(&e.path(), out);
            } else {
                out.push((e.path(), fs::read(e.path()).unwrap()));
            }
        }
    }

    fn holds_a_key(dir: &Path) -> Vec<PathBuf> {
        let mut files = Vec::new();
        files_below(dir, &mut files);
        files
            .into_iter()
            .filter(|(p, b)| {
                p.extension().is_some_and(|e| e == "pem")
                    || b.windows(11).any(|w| w == b"PRIVATE KEY")
            })
            .map(|(p, _)| p)
            .collect()
    }

    /// `ci.yml` leaves this one and the next out by name: GitHub's runners cannot use a code-signing identity from a
    /// keychain made in the test ("no identity found"). A real Mac can, and runs them with `just test`.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_program_signed_twice_has_the_same_identity() {
        let dir = tempfile::tempdir().unwrap();
        let id = test_identity();
        let requirement = |name: &str| {
            let work = dir.path().join(name);
            fs::create_dir(&work).unwrap();
            let p = work.join("program");
            fs::copy("/usr/bin/true", &p).unwrap();
            sign(&p, &id, &work).unwrap();
            let out = Command::new("/usr/bin/codesign")
                .args(["-d", "-r-"])
                .arg(&p)
                .output()
                .unwrap();
            let details = Command::new("/usr/bin/codesign")
                .args(["-dvv"])
                .arg(&p)
                .output()
                .unwrap();
            let details = String::from_utf8_lossy(&details.stderr).into_owned();
            assert!(
                details.contains("Identifier=sh.secret-steward.helper"),
                "{details}"
            );
            assert!(details.contains("flags=0x10000(runtime)"), "{details}");
            assert_eq!(
                holds_a_key(&work),
                Vec::<PathBuf>::new(),
                "the key stayed on disk"
            );
            assert!(!work.join(KEYCHAIN).exists(), "the keychain stayed");
            String::from_utf8(out.stdout).unwrap()
        };
        // What root checks: this signature, and neither another one nor an entitlement.
        let check = |name: &str| {
            let script = signature_check(&sha1_of(&id.certificate_pem).unwrap())
                .unwrap()
                .replace(PROGRAM, &format!("{name}/program"));
            Command::new("/bin/sh")
                .args(["-ec", &script])
                .current_dir(dir.path())
                .stderr(Stdio::null())
                .status()
                .unwrap()
                .success()
        };
        let one = requirement("one");
        assert!(check("one"));
        for (name, entitlement) in [("another", None), ("entitled", Some("get-task-allow"))] {
            let work = dir.path().join(name);
            fs::create_dir(&work).unwrap();
            fs::copy("/usr/bin/true", work.join("program")).unwrap();
            let mut again = Command::new("/usr/bin/codesign");
            again.args(["--force", "--identifier", IDENTIFIER, "--sign", "-"]);
            if let Some(e) = entitlement {
                let file = work.join("e.plist");
                let plist = format!(
                    "<plist version=\"1.0\"><dict><key>com.apple.security.{e}</key><true/></dict></plist>"
                );
                fs::write(&file, plist).unwrap();
                again.arg("--entitlements").arg(file);
            }
            assert!(
                again
                    .arg(work.join("program"))
                    .output()
                    .unwrap()
                    .status
                    .success()
            );
            assert!(!check(name), "{name}");
        }
        assert!(
            one.contains("identifier \"sh.secret-steward.helper\" and certificate leaf"),
            "{one}"
        );
        assert_eq!(one, requirement("two"));
    }

    /// No program of the user may see the key or a password in an argument list while signing runs.
    #[cfg(target_os = "macos")]
    #[test]
    fn no_argument_list_holds_a_password_or_a_key_file() {
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("program");
        fs::copy("/usr/bin/true", &program).unwrap();
        let done = Arc::new(AtomicBool::new(false));
        let watcher = {
            let done = Arc::clone(&done);
            std::thread::spawn(move || {
                let mut seen = Vec::new();
                while !done.load(Ordering::SeqCst) {
                    let ps = Command::new("/bin/ps")
                        .args(["-axww", "-o", "args="])
                        .output()
                        .unwrap();
                    seen.extend(
                        String::from_utf8_lossy(&ps.stdout)
                            .lines()
                            .filter(|l| {
                                l.starts_with("/usr/bin/security")
                                    || l.starts_with("/usr/bin/codesign")
                            })
                            .map(str::to_owned),
                    );
                }
                seen
            })
        };
        sign(&program, &test_identity(), dir.path()).unwrap();
        done.store(true, Ordering::SeqCst);
        for line in watcher.join().unwrap() {
            // A password is 32 hex digits; a key lives in a file ending in .pem.
            assert!(
                !line
                    .split_whitespace()
                    .any(|w| w.len() == 32 && w.chars().all(|c| c.is_ascii_hexdigit())),
                "{line}"
            );
            assert!(
                !line.contains(".pem") && !line.contains(" -p ") && !line.contains(" -k "),
                "{line}"
            );
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_failed_signing_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("program");
        fs::copy("/usr/bin/true", &program).unwrap();
        let mut id = test_identity();
        id.key_pem = zeroize::Zeroizing::new(
            "-----BEGIN EC PRIVATE KEY-----\nbm9wZQ==\n-----END EC PRIVATE KEY-----\n".into(),
        );
        assert!(sign(&program, &id, dir.path()).is_err());
        assert!(!dir.path().join(KEYCHAIN).exists());
        assert_eq!(holds_a_key(dir.path()), Vec::<PathBuf>::new());
    }

    #[test]
    fn the_partition_list_password_is_typed_on_standard_input() {
        let c = partition_list_command("/tmp/x/signing.keychain-db", "00ff").unwrap();
        assert!(c.starts_with("set-key-partition-list ") && c.ends_with("\"\n"));
        assert!(c.contains(" -k 00ff "));
        assert!(partition_list_command("/tmp/a\"b", "00ff").is_err());
    }

    /// The program ends on SIGTERM and takes the material with it. Run as its own process: it exits.
    #[test]
    fn an_interrupt_removes_the_signing_folder() {
        if let Some(dir) = env::var_os("SS_SCRUB_CHILD") {
            let dir = PathBuf::from(dir);
            scrub_on_signal(&dir).unwrap();
            fs::write(dir.join("key.pem"), "secret").unwrap();
            println!("ready");
            std::thread::sleep(std::time::Duration::from_secs(60));
            return;
        }
        for (signal, code) in [("-HUP", 129), ("-INT", 130), ("-TERM", 143)] {
            let dir = tempfile::tempdir().unwrap();
            let work = dir.path().join("stage");
            fs::create_dir(&work).unwrap();
            let mut child = Command::new(env::current_exe().unwrap())
                .args([
                    "--exact",
                    "setup::tests::an_interrupt_removes_the_signing_folder",
                    "--nocapture",
                ])
                .env("SS_SCRUB_CHILD", &work)
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let mut ready = io::BufReader::new(child.stdout.take().unwrap());
            let mut line = String::new();
            while !line.contains("ready") {
                line.clear();
                assert_ne!(io::BufRead::read_line(&mut ready, &mut line).unwrap(), 0);
            }
            assert!(work.join("key.pem").exists());
            Command::new("/bin/kill")
                .args([signal, &child.id().to_string()])
                .status()
                .unwrap();
            assert_eq!(child.wait().unwrap().code(), Some(code), "{signal}");
            assert!(!work.exists(), "the folder survived {signal}");
        }
    }

    #[test]
    fn a_new_passphrase_over_an_old_store_needs_a_yes() {
        let answer = |reply: &'static str| move |_: &str| Ok(reply.to_owned());
        assert!(confirm_new_store(false, |_| unreachable!("nothing to confirm")).is_ok());
        assert!(confirm_new_store(true, answer("yes\n")).is_ok());
        for no in ["", "y\n", "no\n", "yes please\n", "YES\n"] {
            assert!(confirm_new_store(true, answer(no)).is_err(), "{no:?}");
        }
    }
}
