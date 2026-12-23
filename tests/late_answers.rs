//! A folder skipped because nobody had answered its privacy prompt yet is read once someone does.
//! Runs the real binary against a throwaway HOME, so nothing real is scanned or touched.
#![cfg(target_os = "macos")]

use poo::model::RuleKind;
use std::path::PathBuf;
use std::process::Command;

struct Env {
    dir: PathBuf,
}

impl Env {
    /// A home whose only root, with one Rust project in it, is inside ~/Documents.
    fn new(name: &str) -> Env {
        let dir = std::env::temp_dir().join(format!("poo-late-{}-{}", std::process::id(), name));
        let _ = std::fs::remove_dir_all(&dir);
        for d in ["home/Documents/code/app/target/debug", "tmp", "poo/config", "poo/state"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        let dir = std::fs::canonicalize(dir).unwrap();
        let app = dir.join("home/Documents/code/app");
        std::fs::write(app.join("Cargo.toml"), "[package]\nname = \"app\"\n").unwrap();
        std::fs::write(app.join("target/debug/a.bin"), vec![7u8; 3_000_000]).unwrap();
        // Providers shell out to simctl, Docker and Homebrew on the real machine: keep them off.
        let cat = poo::catalog::load(&poo::config::Config::default());
        let off: Vec<String> =
            cat.rules.iter().filter(|r| r.kind == RuleKind::Provider).map(|r| format!("{:?}", r.id)).collect();
        let config = format!(
            "roots = [{:?}]\ndisabled_rules = [{}]\n[scan]\nmin_item_bytes = 1000000\n",
            dir.join("home/Documents/code").to_string_lossy(),
            off.join(", ")
        );
        std::fs::write(dir.join("poo/config/config.toml"), config).unwrap();
        Env { dir }
    }

    /// Notes that ~/Documents first stayed silent `since` seconds ago, and last did `at` ago.
    fn silent(&self, since: i64, at: i64) {
        let now = poo::util::now();
        let note = serde_json::json!({
            self.dir.join("home/Documents").to_str().unwrap(): { "since": now - since, "at": now - at, "full_access": false }
        });
        std::fs::write(self.dir.join("poo/state/silent-folders.json"), note.to_string()).unwrap();
    }

    fn poo(&self, args: &[&str]) -> (serde_json::Value, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_poo"))
            .args(args)
            .env("HOME", self.dir.join("home"))
            .env("TMPDIR", self.dir.join("tmp"))
            .env("POO_HOME", self.dir.join("poo"))
            .env("POO_TRACE", "1")
            .env("NO_COLOR", "1")
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("XDG_STATE_HOME")
            .env_remove("POO_CONFIG_DIR")
            .env_remove("POO_STATE_DIR")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr).to_string();
        assert!(out.status.success(), "poo {args:?} failed: {stderr}");
        (serde_json::from_slice(&out.stdout).unwrap_or_default(), stderr)
    }

    /// Scans: whether the project's build folder is listed, whether ~/Documents was reported
    /// as skipped, and what the scan traced.
    fn scan(&self) -> (bool, bool, String) {
        let (_, trace) = self.poo(&["scan", "--json"]);
        let (v, _) = self.poo(&["ls", "-n", "0", "--json"]);
        let found = v["items"].as_array().unwrap().iter().any(|i| i["path"].as_str().unwrap().ends_with("/code/app/target"));
        let report: serde_json::Value =
            serde_json::from_slice(&std::fs::read(self.dir.join("poo/state/report.json")).unwrap()).unwrap();
        let skipped = report["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().starts_with("skipped ~/Documents"));
        (found, skipped, trace)
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn the_next_scan_reads_a_folder_whose_prompt_was_answered_late() {
    let env = Env::new("next");
    env.silent(5, 5);
    let (found, skipped, trace) = env.scan();
    assert!(found && !skipped, "{trace}");
}

#[test]
fn projects_in_a_skipped_folder_are_walked_once_it_answers() {
    let env = Env::new("walk");
    // Asked an hour after it first stayed silent, a moment ago: left alone for now.
    env.silent(3600, 5);
    let (found, skipped, trace) = env.scan();
    assert!(!found && skipped, "{trace}");
    // Its turn again, and this time it answers: nothing in the file-change journal says so.
    env.silent(7200, 3600);
    let (found, skipped, trace) = env.scan();
    assert!(found && !skipped, "{trace}");
    assert!(trace.contains("full walk: ~/Documents can be read now"), "{trace}");
    // Once is enough.
    let (found, _, trace) = env.scan();
    assert!(found && !trace.contains("full walk:"), "{trace}");
}
