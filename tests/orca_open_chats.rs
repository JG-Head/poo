//! A chat open in Orca keeps its checkout, also once its agent's process is gone and Orca
//! calls the chat "done": out of every plan, and refused again
//! right before removal. Also: Claude Code's process, which macOS names after its version,
//! and a branch nothing was committed on. A script stands in for `orca`; everything runs in a
//! throwaway HOME and POO_HOME. One test: env vars are process-wide.
#![cfg(target_os = "macos")]

use poo::catalog;
use poo::clean::{self, CleanOptions, CleanResult};
use poo::config::Config;
use poo::model::*;
use poo::plan::{self, Admission};
use poo::scan::{self, ScanOptions};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime};

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "init.defaultBranch=main", "-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {:?}: {}", args, String::from_utf8_lossy(&out.stderr));
}

/// Sets every file and folder below `p` two hours back, past `scan.landed_idle_hours`.
fn age(p: &Path) {
    let when = SystemTime::now() - Duration::from_secs(7200);
    if p.is_dir() {
        for e in std::fs::read_dir(p).unwrap().flatten().filter(|e| !e.file_type().unwrap().is_symlink()) {
            age(&e.path());
        }
    }
    std::fs::File::open(p).unwrap().set_times(std::fs::FileTimes::new().set_accessed(when).set_modified(when)).unwrap();
}

struct Sandbox {
    base: PathBuf,
    dev: PathBuf,
    cfg: Config,
    cat: catalog::Catalog,
}

impl Sandbox {
    /// What the stand-in prints; None makes it fail the way Orca does when it is not running.
    fn orca(&self, list: Option<String>) {
        match list {
            Some(s) => std::fs::write(self.base.join("agents.json"), s).unwrap(),
            None => std::fs::remove_file(self.base.join("agents.json")).unwrap(),
        }
        // An answer up to two seconds old is reused.
        std::thread::sleep(Duration::from_millis(2100));
    }
    fn chat(&self, wt: &Path, state: &str) {
        self.orca(Some(
            serde_json::json!({"ok": true, "result": {"truncated": false, "agents": [
                {"worktreeId": format!("repo-id::{}", wt.display()), "kind": "chat", "agent": "claude", "state": state},
            ]}})
            .to_string(),
        ));
    }
    fn no_chats(&self) {
        self.orca(Some(r#"{"ok":true,"result":{"truncated":false,"agents":[]}}"#.into()));
    }
    fn scan(&self) -> Report {
        let roots = Some(vec![self.dev.clone()]);
        scan::scan(&self.cfg, &self.cat, &ScanOptions { roots, no_providers: true, roots_only: true, full: true, ..Default::default() })
    }
    fn clean(&self, i: &Item, mode: RiskLevel, dry_run: bool) -> CleanResult {
        clean::clean(&[i.clone()], &self.cat, &CleanOptions { dry_run, mode, ..Default::default() })
    }
    /// Plans a clean without flags would take the worktree in.
    fn plans(&self, r: &Report, p: &Path) -> Vec<String> {
        self.cat
            .plans
            .iter()
            .filter(|pl| r.items.iter().any(|i| i.path == p.to_string_lossy() && plan::eligible(pl, i) && Admission::default().admits(&self.cat, i)))
            .map(|pl| pl.id.clone())
            .collect()
    }
}

fn at(r: &Report, p: &Path) -> Item {
    r.items.iter().find(|i| i.path == p.to_string_lossy()).unwrap_or_else(|| panic!("no item for {}", p.display())).clone()
}

fn why(r: &CleanResult) -> (String, String) {
    (r.results[0].status.clone(), r.results[0].reason.clone().unwrap_or_default())
}

#[test]
fn a_checkout_with_an_open_chat_stays() {
    let base = std::env::temp_dir().join(format!("poo-orca-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let base = std::fs::canonicalize(&base).unwrap();
    let home = base.join("home");
    let dev = home.join("orca/workspaces");
    let bin = base.join("bin");
    for d in [&dev, &bin, &base.join("poo/config")] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(base.join("poo/config/config.toml"), "[scan]\nmin_item_bytes = 1\n").unwrap();
    std::fs::write(bin.join("orca"), format!("#!/bin/sh\n[ \"$1 $2\" = \"agent list\" ] && exec cat '{}/agents.json'\nexit 1\n", base.display())).unwrap();
    std::fs::set_permissions(bin.join("orca"), std::fs::Permissions::from_mode(0o755)).unwrap();
    std::env::set_var("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap()));
    std::env::set_var("HOME", &home);
    std::env::set_var("POO_HOME", base.join("poo"));
    std::env::set_var("POO_CLEAN_ONLY_UNDER", &home);
    std::env::set_var("POO_NO_TELEMETRY", "1");
    std::env::remove_var("POO_STATE_DIR");
    std::env::remove_var("POO_READ_ONLY");
    let cfg = Config::load().unwrap();
    let cat = catalog::load(&cfg);
    let s = Sandbox { base: base.clone(), dev: dev.clone(), cfg, cat };

    let repo = dev.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    std::fs::write(repo.join(".gitignore"), "node_modules/\n").unwrap();
    std::fs::write(repo.join("package.json"), "{}\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-qm", "base"]);
    // `trout`: clean, its commit is in main, with build output. `fresh`: nothing committed yet.
    let wt = dev.join("trout");
    let fresh = dev.join("fresh");
    git(&repo, &["worktree", "add", "-q", "-b", "trout", &wt.to_string_lossy()]);
    std::fs::write(wt.join("a.txt"), "a\n").unwrap();
    git(&wt, &["add", "-A"]);
    git(&wt, &["commit", "-qm", "work"]);
    git(&repo, &["merge", "-q", "--ff-only", "trout"]);
    git(&repo, &["worktree", "add", "-q", "-b", "fresh", &fresh.to_string_lossy()]);
    let deps = wt.join("node_modules");
    std::fs::create_dir_all(deps.join("x")).unwrap();
    std::fs::write(deps.join("x/index.js"), vec![b'x'; 50_000]).unwrap();
    age(&dev);

    // Nothing open: cold, in the nightly plan, and a clean would take it.
    s.no_chats();
    let r = s.scan();
    let cold = at(&r, &wt);
    assert_eq!(cold.tier, Tier::Cold, "{:?}", cold.reasons);
    assert!(s.plans(&r, &wt).contains(&"stale".to_string()));
    assert_eq!(why(&s.clean(&cold, RiskLevel::Standard, true)).0, "would-clean");
    let f = at(&r, &fresh);
    assert!(f.tier.rank() > Tier::Cold.rank(), "a branch with no commits yet has not landed: {:?}", f.reasons);
    assert!(s.plans(&r, &fresh).is_empty(), "{:?}", s.plans(&r, &fresh));

    // A chat in any state, none with a process in the checkout: out of every plan, and the
    // item scanned before the chat opened is refused right before removal.
    for state in ["working", "waiting", "done"] {
        s.chat(&wt, state);
        let r = s.scan();
        let i = at(&r, &wt);
        assert_eq!(i.tier, Tier::Warm, "{}: {:?}", state, i.reasons);
        assert!(s.plans(&r, &wt).is_empty(), "{}: {:?}", state, s.plans(&r, &wt));
        assert_eq!(at(&r, &deps).tier, Tier::Cold, "what it built can still go");
        let (st, e) = why(&s.clean(&cold, RiskLevel::Standard, false));
        assert_eq!(st, "skipped", "{}", state);
        assert!(e.contains("open in Orca (claude chat)") && e.contains("--include-in-use"), "{}", e);
        assert!(wt.join("a.txt").exists());
    }
    assert_eq!(why(&s.clean(&cold, RiskLevel::Force, true)).0, "would-clean", "someone who asks for it can still remove it");

    // Orca does not answer: the checkouts it made stay.
    s.orca(None);
    let r = s.scan();
    assert!(s.plans(&r, &wt).is_empty());
    let (st, e) = why(&s.clean(&cold, RiskLevel::Standard, false));
    assert!(st == "skipped" && e.contains("not answering"), "{} {}", st, e);

    // Claude Code in the checkout, run through a link to a file named after its version.
    s.no_chats();
    let versions = base.join("claude/versions");
    std::fs::create_dir_all(&versions).unwrap();
    std::fs::copy("/bin/sleep", versions.join("2.1.346")).unwrap();
    std::os::unix::fs::symlink(versions.join("2.1.346"), bin.join("claude")).unwrap();
    let mut agent = Command::new(bin.join("claude")).arg("60").current_dir(&wt).spawn().unwrap();
    let t = Instant::now();
    while poo::procs::presence_inside(&poo::procs::list(), &wt) != ["claude"] {
        assert!(t.elapsed() < Duration::from_secs(10), "claude not seen: {:?}", poo::procs::list().iter().find(|p| p.pid == agent.id() as i32));
        std::thread::sleep(Duration::from_millis(100));
    }
    let (st, e) = why(&s.clean(&cold, RiskLevel::Standard, false));
    let _ = agent.kill();
    let _ = agent.wait();
    assert!(st == "skipped" && e.contains("claude is open here"), "{} {}", st, e);

    // The chat closed: it goes, and its branch stays.
    let (st, e) = why(&s.clean(&cold, RiskLevel::Standard, false));
    assert_eq!(st, "cleaned", "{}", e);
    assert!(!wt.exists());
    git(&repo, &["rev-parse", "--verify", "-q", "trout"]);
    let _ = std::fs::remove_dir_all(&base);
}
