//! A folder a running program was started from is in use: deleting it breaks that process the
//! next time it starts the program again, and frees nothing until it exits (#67).
//!
//! Unix only: it cleans, and cleaning is not supported on Windows yet.
#![cfg(unix)]
use poo::{
    catalog,
    clean::{self, CleanOptions},
    config::Config,
    model::{RiskLevel, Tier},
    scan::{self, ScanOptions},
};
use std::process::{Child, Command};

struct Sandbox {
    base: std::path::PathBuf,
    children: Vec<Child>,
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        for c in &mut self.children {
            let _ = c.kill();
            let _ = c.wait();
        }
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

/// What the copies run: this test binary, sleeping in `stand_in`. A copy of /bin/sleep will not
/// do: macOS kills a copied platform binary within half a second.
fn program(at: &std::path::Path) {
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::copy(std::env::current_exe().unwrap(), at).unwrap();
    // Built long ago: a file written in the last hour makes its folder hot by itself.
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(30 * 86400);
    std::fs::File::open(at).unwrap().set_times(std::fs::FileTimes::new().set_modified(old)).unwrap();
}

#[test]
#[ignore]
fn stand_in() {
    if std::env::var_os("POO_STAND_IN").is_some() {
        std::thread::sleep(std::time::Duration::from_secs(60));
    }
}

fn start(sb: &mut Sandbox, exe: &std::path::Path) -> u32 {
    let child = Command::new(exe)
        .args(["--exact", "stand_in", "--ignored", "--test-threads=1"])
        .env("POO_STAND_IN", "1")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let pid = child.id();
    sb.children.push(child);
    // The system reports the program file once the process has started it.
    for _ in 0..100 {
        if poo::procs::list().iter().any(|p| p.pid == pid as i32 && p.exe.is_some()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    pid
}

#[test]
fn a_running_program_keeps_its_folder_and_version() {
    let tmp = std::fs::canonicalize(std::env::temp_dir()).unwrap();
    let mut sb = Sandbox { base: tmp.join(format!("poo-running-program-{}", std::process::id())), children: vec![] };
    let home = sb.base.join("home");
    let project = home.join("project");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("Cargo.toml"), "").unwrap();
    let app = project.join("target/debug/app");
    program(&app);
    // Claude Code's native installer: each version is the program file itself, and
    // ~/.local/bin/claude points at the newest.
    let versions = home.join(".local/share/claude/versions");
    program(&versions.join("1.0.1"));
    for v in ["1.0.2", "1.0.3"] {
        std::fs::write(versions.join(v), "a newer build").unwrap();
    }
    std::fs::create_dir_all(home.join(".local/bin")).unwrap();
    std::os::unix::fs::symlink(versions.join("1.0.3"), home.join(".local/bin/claude")).unwrap();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(30 * 86400);
    for (v, age) in [("1.0.1", 3), ("1.0.2", 2)] {
        let t = old - std::time::Duration::from_secs(age * 86400);
        std::fs::File::open(versions.join(v)).unwrap().set_times(std::fs::FileTimes::new().set_modified(t)).unwrap();
    }
    std::env::set_var("HOME", &home);
    std::env::set_var("POO_HOME", sb.base.join("poo"));
    std::env::set_var("POO_CLEAN_ONLY_UNDER", &home);
    let mut cfg = Config::load().unwrap();
    cfg.scan.min_item_bytes = 1;
    let cat = catalog::load(&cfg);
    let opts = ScanOptions { roots: Some(vec![project.clone()]), roots_only: true, no_providers: true, ..Default::default() };
    let force = CleanOptions { mode: RiskLevel::Force, ..Default::default() };

    // Nothing runs from target: it is an ordinary build folder.
    let report = scan::scan(&cfg, &cat, &opts);
    let target = report.items.iter().find(|i| i.rule == "rust.target").expect("target in report").clone();
    assert_ne!(target.tier, Tier::Hot);
    assert!(clean::admit(&target, &cat, &force, &poo::procs::list()).is_ok());

    // Started after the scan: cleaning checks again.
    let pid = start(&mut sb, &app);
    let err = clean::admit(&target, &cat, &force, &poo::procs::list()).unwrap_err();
    assert!(err.contains("runs a program from here") && err.contains(&pid.to_string()), "{err}");

    // The next scan holds it as in use, whatever mode short of dangerous.
    let report = scan::scan(&cfg, &cat, &opts);
    let hot = report.items.iter().find(|i| i.rule == "rust.target").unwrap();
    assert_eq!(hot.tier, Tier::Hot, "{:?}", hot.reasons);
    assert!(hot.risks.iter().any(|r| r.tag == "app-running" && r.level == RiskLevel::Danger));

    // #67: an older Claude Code version a session still runs. The provider lists it (it is not
    // the symlink's target or the newest other), and the running check finds the process.
    let rule = cat.rule("claude.cli-versions").expect("rule");
    let listed: Vec<String> = poo::providers::versions(rule).into_iter().map(|r| r.name).collect();
    assert_eq!(listed, vec!["1.0.1".to_string()]);
    let pid = start(&mut sb, &versions.join("1.0.1"));
    let procs = poo::procs::list();
    let found = poo::procs::running_from(&procs, &versions.join("1.0.1")).expect("the running version");
    assert_eq!(found.pid, pid as i32);
    assert!(poo::procs::running_from(&procs, &versions.join("1.0.2")).is_none());
    // Both stand-ins were still running at the end: nothing above passed on a dead process.
    for c in &mut sb.children {
        assert!(c.try_wait().unwrap().is_none(), "a stand-in exited early");
    }
}
