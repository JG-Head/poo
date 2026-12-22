//! `git worktree remove --force` that fails partway: git keeps deleting after the entry it
//! cannot remove and forgets the worktree, so files the config backup copied may be gone from
//! the folder. The backup must stay, and the error must say where it is.
#![cfg(unix)]

use poo::catalog;
use poo::clean::{self, CleanOptions};
use poo::config::Config;
use poo::model::*;
use poo::scan::{self, ScanOptions};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "init.defaultBranch=main", "-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {:?}: {}", args, String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn a_failed_git_removal_keeps_the_config_backup() {
    // Root deletes from a read-only folder, so git would not fail.
    let uid = Command::new("id").arg("-u").output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    if uid == "0" {
        eprintln!("skipped: running as root");
        return;
    }
    let base = std::env::temp_dir().join(format!("poo-wt-partial-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let base = std::fs::canonicalize(&base).unwrap();
    let home = base.join("home");
    let dev = home.join("dev");
    std::fs::create_dir_all(&dev).unwrap();
    std::fs::create_dir_all(base.join("poo/config")).unwrap();
    std::fs::write(base.join("poo/config/config.toml"), "[scan]\nmin_item_bytes = 1\n").unwrap();
    std::env::set_var("HOME", &home);
    std::env::set_var("POO_HOME", base.join("poo"));
    std::env::set_var("POO_CLEAN_ONLY_UNDER", &home);
    std::env::set_var("POO_NO_TELEMETRY", "1");
    std::env::remove_var("POO_STATE_DIR");
    std::env::remove_var("POO_READ_ONLY");
    let cfg = Config::load().unwrap();
    let cat = catalog::load(&cfg);

    let repo = dev.join("repo");
    std::fs::create_dir_all(repo.join("locked")).unwrap();
    std::fs::write(repo.join(".gitignore"), ".env\n").unwrap();
    std::fs::write(repo.join("locked/f"), "t\n").unwrap();
    std::fs::write(repo.join("a.txt"), "one\n").unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-qm", "init"]);
    let wt = dev.join("wt");
    git(&repo, &["worktree", "add", "-q", "-b", "feat", &wt.to_string_lossy()]);
    std::fs::write(wt.join(".env"), "SECRET=1\n").unwrap();
    // git cannot delete locked/f, after deleting whatever its directory listing gave first.
    std::fs::set_permissions(wt.join("locked"), std::fs::Permissions::from_mode(0o555)).unwrap();

    let opts = ScanOptions { roots: Some(vec![dev.clone()]), no_providers: true, ..Default::default() };
    let item = scan::scan(&cfg, &cat, &opts).items.into_iter().find(|i| Path::new(&i.path) == wt).expect("worktree item");
    let res = clean::clean(&[item], &cat, &CleanOptions { mode: RiskLevel::Force, backup: cfg.backup.clone(), ..Default::default() });
    let _ = std::fs::set_permissions(wt.join("locked"), std::fs::Permissions::from_mode(0o755));

    let r = &res.results[0];
    assert_ne!(r.status, "cleaned", "git removal should have failed: {:?}", r);
    let backup = poo::backup::list().into_iter().find(|b| b.source == wt.to_string_lossy() && b.kind == "files");
    let saved = backup.as_ref().and_then(|b| b.path.clone()).map(PathBuf::from);
    let kept = saved.as_ref().is_some_and(|p| std::fs::read_to_string(p.join(".env")).is_ok_and(|s| s == "SECRET=1\n"));
    assert!(kept, ".env backup was dropped after git removed part of the worktree (.env still there: {}): {:?}", wt.join(".env").exists(), r);
    let mode = std::fs::metadata(poo::backup::dir()).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o700, "the backups folder holding .env copies is readable by others: {:o}", mode);
    let id = backup.unwrap().id;
    assert!(r.reason.as_deref().unwrap_or_default().contains(&format!("backup {}", id)), "error does not say where the backup is: {:?}", r.reason);
    let _ = std::fs::remove_dir_all(&base);
}
