//! Registering the MCP server with Claude Code from the app: the app (and launchd) starts poo
//! with only the system folders on PATH, while the native installer puts `claude` in
//! ~/.local/bin. poo finds it there, so it must also run it from there (#35).
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

fn poo(home: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_poo"))
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .env("HOME", home)
        .env("POO_HOME", home.join(".poo"))
        .env("POO_NO_UPDATE_CHECK", "1")
        .env("POO_NO_TELEMETRY", "1")
        .output()
        .unwrap()
}

/// A home with Claude Code's config folder and `claude` in ~/.local/bin running `script`.
fn home_with_claude(name: &str, script: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let home = std::env::temp_dir().join(format!("poo-agent-install-{}-{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let home = home.canonicalize().unwrap();
    let bin = home.join(".local/bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(home.join(".claude")).unwrap();
    let claude = bin.join("claude");
    std::fs::write(&claude, format!("#!/bin/sh\n{}\n", script)).unwrap();
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    (home, bin)
}

#[test]
fn claude_in_local_bin_is_run_from_there_with_the_app_path() {
    let (home, bin) = home_with_claude("ok", "echo \"$* | PATH=$PATH\" >> \"$HOME/claude.log\"");

    let out = poo(&home, &["integration", "install", "claude", "--yes"]);
    assert!(out.status.success(), "install failed: {}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let log = std::fs::read_to_string(home.join("claude.log")).unwrap_or_default();
    let add = log.lines().find(|l| l.starts_with("mcp add --scope user poo -- ")).unwrap_or_else(|| panic!("no `claude mcp add` ran:\n{}", log));
    // `claude` finds tools installed beside it (a `#!/usr/bin/env node` launcher, for one).
    assert!(add.contains(&format!("PATH={}:", bin.display())), "{}", add);

    std::fs::remove_file(home.join("claude.log")).unwrap();
    let out = poo(&home, &["integration", "uninstall", "claude"]);
    assert!(out.status.success(), "uninstall failed: {}", String::from_utf8_lossy(&out.stderr));
    let log = std::fs::read_to_string(home.join("claude.log")).unwrap_or_default();
    assert!(log.contains("mcp remove --scope user poo"), "no `claude mcp remove` ran:\n{}", log);
    let _ = std::fs::remove_dir_all(&home);
}

/// The app shows only the error message, so it says why an install failed, not just how many.
#[test]
fn a_failed_install_says_why() {
    let (home, _) = home_with_claude("fail", "[ \"$2\" = add ] && { echo 'MCP server poo already exists' >&2; exit 1; }; exit 0");
    let out = poo(&home, &["integration", "install", "claude", "--yes", "--json"]);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("1 of the installs failed (claude: failed: claude mcp add failed: MCP server poo already exists)"), "{}", err);
    let _ = std::fs::remove_dir_all(&home);
}
