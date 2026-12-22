//! An agent's call while another poo holds the scan lock: past `scan.mcp_wait_seconds` it
//! answers from the last report and says how old it is. A clean by ids does not wait: it
//! cleans what the agent picked from that report, checking each item again (use since the
//! scan included); a clean by plan answers busy. Answers are current again once the other
//! scan lets go. Runs the real binary against a throwaway HOME, so nothing real is scanned or
//! touched.
#![cfg(target_os = "macos")]

use poo::model::RuleKind;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::io::AsRawFd;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

struct Session {
    child: std::process::Child,
    out: BufReader<std::process::ChildStdout>,
    next: u64,
}

impl Session {
    fn call(&mut self, name: &str, args: Value) -> Value {
        self.next += 1;
        let msg = json!({"jsonrpc": "2.0", "id": self.next, "method": "tools/call", "params": {"name": name, "arguments": args}});
        writeln!(self.child.stdin.as_mut().unwrap(), "{}", msg).unwrap();
        let mut line = String::new();
        self.out.read_line(&mut line).unwrap();
        let v: Value = serde_json::from_str(&line).unwrap();
        v["result"].clone()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn poo(dir: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_poo"));
    c.env("HOME", dir.join("home"))
        .env("TMPDIR", dir.join("tmp"))
        .env("POO_HOME", dir.join("poo"))
        .env("POO_CLEAN_ONLY_UNDER", dir.join("home/dev"))
        .env("POO_NO_UPDATE_CHECK", "1")
        .env("POO_NO_TELEMETRY", "1")
        .env_remove("POO_READ_ONLY")
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("XDG_STATE_HOME")
        .env_remove("POO_CONFIG_DIR")
        .env_remove("POO_STATE_DIR");
    c
}

fn stale_note(v: &Value) -> Option<String> {
    v["structuredContent"]["warnings"].as_array()?.iter().filter_map(|w| w.as_str()).find(|w| w.contains("is still running")).map(String::from)
}

/// A sandbox with one 2 MB build folder under the configured root, scanned once. Providers
/// shell out to simctl, Docker and Homebrew on the real machine: they stay off.
fn sandbox(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("poo-mcp-busy-{}-{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for d in ["tmp", "poo/config", "home/dev/app/src", "home/dev/app/target/debug"] {
        std::fs::create_dir_all(dir.join(d)).unwrap();
    }
    let dir = std::fs::canonicalize(dir).unwrap();
    let app = dir.join("home/dev/app");
    std::fs::write(app.join("Cargo.toml"), "[package]\n").unwrap();
    let target = app.join("target");
    std::fs::write(target.join("debug/a.bin"), vec![7u8; 2_000_000]).unwrap();
    // Untouched for 60 days: an unused build anything may clean.
    let old = std::time::SystemTime::now() - Duration::from_secs(60 * 86400);
    for p in [target.join("debug/a.bin"), app.join("Cargo.toml"), target.join("debug"), target.clone(), app.join("src"), app.clone()] {
        std::fs::File::open(&p).unwrap().set_times(std::fs::FileTimes::new().set_accessed(old).set_modified(old)).unwrap();
    }
    let cat = poo::catalog::load(&poo::config::Config::default());
    let off: Vec<String> = cat.rules.iter().filter(|r| r.kind == RuleKind::Provider && !r.id.starts_with("git.")).map(|r| format!("{:?}", r.id)).collect();
    std::fs::write(
        dir.join("poo/config/config.toml"),
        format!(
            "roots = [{:?}]\ndisabled_rules = [{}]\n[scan]\nmin_item_bytes = 1000000\nfresh_seconds = 1\nmcp_wait_seconds = 1\n",
            dir.join("home/dev").to_string_lossy(),
            off.join(", ")
        ),
    )
    .unwrap();
    let out = poo(&dir).args(["scan", "--json"]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    (dir, target)
}

/// Takes the scan lock as another poo would, after a scan that crashed left its name there:
/// an older poo, which writes no name into the lock file.
fn hold_scan_lock(dir: &Path) -> std::fs::File {
    let gone = {
        let mut c = Command::new("/usr/bin/true").spawn().unwrap();
        c.wait().unwrap();
        c.id()
    };
    let lock_path = dir.join("poo/state/scan.lock");
    std::fs::write(&lock_path, format!("{} 1\n", gone)).unwrap();
    let lock = std::fs::OpenOptions::new().write(true).open(&lock_path).unwrap();
    assert_eq!(unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) }, 0);
    lock
}

fn saved_report(dir: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(dir.join("poo/state/report.json")).unwrap()).unwrap()
}

/// Makes the saved report look `secs` older.
fn age_report(dir: &Path, secs: i64) {
    let mut r = saved_report(dir);
    r["scanned_at"] = json!(r["scanned_at"].as_i64().unwrap() - secs);
    std::fs::write(dir.join("poo/state/report.json"), serde_json::to_vec(&r).unwrap()).unwrap();
}

fn item_id(dir: &Path, target: &Path) -> String {
    let r = saved_report(dir);
    let i = r["items"].as_array().unwrap().iter().find(|i| i["path"].as_str() == Some(&*target.to_string_lossy()));
    i.unwrap_or_else(|| panic!("{}", r))["id"].as_str().unwrap().to_string()
}

/// A clean by id with a report a few minutes old brings it up to date from the journal first,
/// and saves it: only in its turn, never over another poo's scan.
#[test]
fn a_clean_by_id_updates_the_report_only_in_its_turn() {
    let (dir, target) = sandbox("turn");
    let id = item_id(&dir, &target);
    age_report(&dir, 600);
    let before = std::fs::read(dir.join("poo/state/report.json")).unwrap();
    let lock = hold_scan_lock(&dir);
    let mut clean = poo(&dir).args(["clean", &id, "--dry-run", "--json"]).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    std::thread::sleep(Duration::from_secs(3));
    let during = std::fs::read(dir.join("poo/state/report.json")).unwrap();
    let still_waiting = clean.try_wait().unwrap().is_none();
    drop(lock);
    let out = clean.wait_with_output().unwrap();
    assert!(during == before, "saved the report while another poo's scan held the lock");
    assert!(still_waiting, "finished without waiting its turn");
    assert!(out.status.success());
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["results"][0]["id"], json!(id), "{}", v);
    assert!(saved_report(&dir)["scanned_at"].as_i64().unwrap() > now() - 60, "the update it waited for was saved");
    assert!(target.join("debug/a.bin").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64
}

#[test]
fn answers_from_the_last_report_while_another_scan_runs() {
    let (dir, target) = sandbox("answers");
    std::thread::sleep(Duration::from_millis(1200));
    let lock = hold_scan_lock(&dir);

    let mut child = poo(&dir).arg("mcp").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let out = BufReader::new(child.stdout.take().unwrap());
    let mut s = Session { child, out, next: 0 };

    let t = Instant::now();
    let plan = s.call("plan", json!({"plan": "stale"}));
    assert!(t.elapsed() >= Duration::from_secs(1), "answered before its wait was up");
    assert_eq!(plan["isError"], false, "{}", plan);
    let note = stale_note(&plan).unwrap_or_else(|| panic!("a plan from the last report must say so: {}", plan));
    assert!(note.starts_with("another poo scan is still running"), "names the scan that crashed: {}", note);
    assert!(note.contains("from the report poo saved") && note.contains("ago"), "{}", note);
    assert!(!note.contains(&*dir.to_string_lossy()), "{}", note);

    let overview = s.call("overview", json!({}));
    assert_eq!(overview["isError"], false, "{}", overview);
    assert!(stale_note(&overview).is_some(), "{}", overview);

    let listed = s.call("list_items", json!({}));
    assert!(stale_note(&listed).is_some(), "{}", listed);
    let ours = |i: &&Value| i["path"].as_str().is_some_and(|p| p.starts_with(&*dir.to_string_lossy()));
    let ids: Vec<Value> = listed["structuredContent"]["items"].as_array().unwrap().iter().filter(ours).map(|i| i["id"].clone()).collect();
    assert_eq!(ids, vec![json!(item_id(&dir, &target))], "{}", listed);
    let status = |v: &Value| v["structuredContent"]["results"][0]["status"].as_str().unwrap_or_default().to_string();
    let reason = |v: &Value| v["structuredContent"]["results"][0]["reason"].as_str().unwrap_or_default().to_string();

    // A plan is planned again, and never from a report being replaced: busy.
    let clean = s.call("clean", json!({"plan": "stale"}));
    assert_eq!(clean["structuredContent"]["status"], "busy", "{}", clean);
    assert!(clean["structuredContent"]["message"].as_str().unwrap().contains("nothing was cleaned"), "{}", clean);

    // Ids the agent picked from that report: no wait, each item checked again, and it says so.
    let t = Instant::now();
    let clean = s.call("clean", json!({"ids": ids}));
    assert!(t.elapsed() < Duration::from_secs(1), "waited {:?}", t.elapsed());
    assert_eq!(status(&clean), "would-clean", "{}", clean);
    let note = stale_note(&clean).unwrap_or_else(|| panic!("a clean from the last report must say so: {}", clean));
    assert!(note.contains("from the report poo saved") && note.contains("checked again"), "{}", note);

    // An id that report does not have: busy at once, named, nothing cleaned.
    let t = Instant::now();
    let clean = s.call("clean", json!({"ids": [ids[0], "f00d"], "dry_run": false, "approved_by_user": true}));
    assert!(t.elapsed() < Duration::from_secs(1), "waited {:?}", t.elapsed());
    assert_eq!(clean["structuredContent"]["status"], "busy", "{}", clean);
    let msg = clean["structuredContent"]["message"].as_str().unwrap();
    assert!(msg.contains("`f00d`") && msg.contains("nothing was cleaned"), "{}", msg);
    assert!(target.join("debug/a.bin").exists());

    // Used since that report: refused as it would be after an update.
    std::fs::write(target.join("debug/b.bin"), "new").unwrap();
    let clean = s.call("clean", json!({"ids": ids, "dry_run": false, "approved_by_user": true}));
    assert_eq!(status(&clean), "skipped", "{}", clean);
    assert!(reason(&clean).contains("since the scan") && reason(&clean).contains("in-use"), "{}", clean);
    assert!(target.join("debug/a.bin").exists());

    // Unused again (that file went): cleaned now, while the other scan still runs.
    std::fs::remove_file(target.join("debug/b.bin")).unwrap();
    let t = Instant::now();
    let clean = s.call("clean", json!({"ids": ids, "dry_run": false, "approved_by_user": true}));
    assert!(t.elapsed() < Duration::from_secs(5), "waited {:?}", t.elapsed());
    assert_eq!(status(&clean), "cleaned", "{}", clean);
    assert!(!target.exists());
    // The saved report is the other scan's to write until it lets go.
    assert!(saved_report(&dir)["items"].as_array().unwrap().iter().any(|i| i["id"] == ids[0]), "wrote the report over another poo's scan");

    // The other scan lets go: the update that was waiting runs, and answers are current.
    drop(lock);
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let v = s.call("overview", json!({}));
        assert_eq!(v["isError"], false, "{}", v);
        if stale_note(&v).is_none() {
            break;
        }
        assert!(Instant::now() < deadline, "still answering from the last report a minute after the lock was let go: {}", v);
    }
    // ...and what was cleaned is gone from the saved report.
    let deadline = Instant::now() + Duration::from_secs(60);
    while saved_report(&dir)["items"].as_array().unwrap().iter().any(|i| i["id"] == ids[0]) {
        assert!(Instant::now() < deadline, "the saved report still lists what was cleaned");
        std::thread::sleep(Duration::from_millis(100));
    }
    drop(s);
    let _ = std::fs::remove_dir_all(&dir);
}
