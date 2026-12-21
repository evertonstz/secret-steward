//! Builds the Swift half. CryptoKit's Secure Enclave keys and the Touch ID control exist only for Swift.

use std::{env, path::PathBuf, process::Command};

const MIN_MACOS: &str = "14.0";

fn output(cmd: &mut Command) -> Result<String, String> {
    let out = cmd.output().map_err(|e| format!("{cmd:?}: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    } else {
        Err(format!(
            "{cmd:?}:\n{}",
            String::from_utf8_lossy(&out.stderr)
        ))
    }
}

fn main() -> Result<(), String> {
    println!("cargo:rerun-if-changed=swift");
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return Ok(());
    }
    let out = PathBuf::from(env::var("OUT_DIR").map_err(|e| e.to_string())?);
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        _ => "x86_64",
    };
    let sdk = output(Command::new("/usr/bin/xcrun").args(["--sdk", "macosx", "--show-sdk-path"]))?;
    let is_release = env::var("PROFILE").as_deref() == Ok("release");
    let mut sources: Vec<PathBuf> = std::fs::read_dir("swift")
        .map_err(|e| e.to_string())?
        .filter_map(|f| f.ok().map(|f| f.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "swift"))
        // Only a test calls it.
        .filter(|p| !is_release || !p.ends_with("Echo.swift"))
        .collect();
    sources.sort();
    output(
        Command::new("/usr/bin/xcrun")
            .args([
                "--sdk",
                "macosx",
                "swiftc",
                "-emit-library",
                "-static",
                "-O",
                "-whole-module-optimization",
                "-swift-version",
                "5",
                "-warnings-as-errors",
                // SwiftUI's macros run in a helper that the compiler puts in a sandbox of its own. Homebrew builds in one
                // already, and macOS allows none inside another.
                "-disable-sandbox",
                "-module-name",
                "StewardMac",
                "-sdk",
                &sdk,
            ])
            .args(["-target", &format!("{arch}-apple-macosx{MIN_MACOS}")])
            .arg("-module-cache-path")
            .arg(out.join("modules"))
            .arg("-o")
            .arg(out.join("libsteward_swift.a"))
            .args(&sources),
    )?;
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=steward_swift");
    println!("cargo:rustc-link-search=native={sdk}/usr/lib/swift");
    if let Ok(swiftc) = output(Command::new("/usr/bin/xcrun").args(["--find", "swiftc"]))
        && let Some(usr) = PathBuf::from(swiftc).parent().and_then(|p| p.parent())
    {
        println!(
            "cargo:rustc-link-search=native={}",
            usr.join("lib/swift/macosx").display()
        );
    }
    for f in [
        "AppKit",
        "CryptoKit",
        "Foundation",
        "LocalAuthentication",
        "LocalAuthenticationEmbeddedUI",
        "Security",
        "SwiftUI",
    ] {
        println!("cargo:rustc-link-lib=framework={f}");
    }
    Ok(())
}
