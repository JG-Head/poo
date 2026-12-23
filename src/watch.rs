//! `poo watch`: keeps the report current while someone is looking (the app, a terminal).
//! File changes stream in from FSEvents; after a quiet moment poo updates the report from
//! the journal, so only what changed is measured again.

use crate::ops::Ctx;
use crate::scan::{self, ScanOptions};
use crate::util::{bytes, now};
use anyhow::Result;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

pub struct WatchOptions {
    /// Quiet time after the last change before updating.
    pub debounce: Duration,
    /// Update at least this often anyway (ages move tiers, other apps use the disk).
    pub every: Duration,
    pub json: bool,
}

/// Minimum gap between consecutive dev-triggered updates under continuous churn.
/// An isolated change after a quiet period still updates right after `debounce`.
const DEV_GAP: Duration = Duration::from_secs(15);
/// Changes outside dev folders (app caches churn constantly) update at most this often.
const OTHER_GAP: Duration = Duration::from_secs(60);
/// A clean in progress holds updates back (its own deletions would trigger them, and the
/// clean saves the report itself), but never longer than this.
const CLEAN_HOLD: Duration = Duration::from_secs(10 * 60);
/// A build that keeps writing still shows up this often.
const MAX_WAIT: Duration = Duration::from_secs(30);

pub fn run(ctx: &mut Ctx, o: &WatchOptions) -> Result<()> {
    let (roots, _, _) = scan::scan_roots(&ctx.cfg, &ctx.cat);
    let watched = scan::watch_roots(&roots);
    let (tx, rx) = mpsc::channel::<Vec<PathBuf>>();
    let w = watched.clone();
    let latency = (o.debounce.as_secs_f64() * 0.5).clamp(0.2, 1.0);
    std::thread::spawn(move || crate::fsevents::watch(&w, latency, tx));
    // The app starts it (macOS only): leave with the app.
    #[cfg(unix)]
    let parent = unsafe { libc::getppid() };
    // Started with a pipe on stdin (the app): leave when it closes, even if the app crashed.
    #[cfg(unix)]
    {
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        if unsafe { libc::fstat(0, &mut st) } == 0 && (st.st_mode & libc::S_IFMT) == libc::S_IFIFO {
            std::thread::spawn(|| {
                let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
                std::process::exit(0);
            });
        }
    }
    let state = crate::config::state_dir();
    let config_file = crate::config::config_dir().join("config.toml");
    let mut config_mtime = crate::fsutil::mtime(&config_file);

    emit(o.json, json!({"event": "ready", "roots": roots, "watching": watched}), &format!("watching {} folders for changes (Ctrl-C to stop)", watched.len()));
    let mut known = update(ctx, o, 0);

    let mut last_update = Instant::now();
    let mut first_dev: Option<Instant> = None;
    let mut last_dev = Instant::now();
    let mut other = false;
    let mut changed = 0usize;
    let mut held_since: Option<Instant> = None;
    loop {
        // Started by the app: leave with it.
        #[cfg(unix)]
        if parent != 1 && unsafe { libc::getppid() } == 1 {
            return Ok(());
        }
        let wait = if first_dev.is_some() || other { Duration::from_millis(500) } else { Duration::from_secs(2) };
        match rx.recv_timeout(wait) {
            Ok(batch) => {
                for p in batch {
                    if path_in_prefix(&p, &state) {
                        continue;
                    }
                    if path_in_any(&p, &roots) {
                        first_dev.get_or_insert_with(Instant::now);
                        last_dev = Instant::now();
                        changed += 1;
                    } else if scan::nearest_known(&p, &known).is_some() {
                        other = true;
                        changed += 1;
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                emit(o.json, json!({"event": "error", "message": "the file-change stream stopped"}), "the file-change stream stopped");
                anyhow::bail!("the file-change stream stopped");
            }
        }
        let config_now = crate::fsutil::mtime(&config_file);
        let config_changed = config_now != config_mtime;
        let dev_due = is_dev_due(first_dev, last_dev, last_update, o.debounce);
        let other_due = other && last_update.elapsed() >= OTHER_GAP;
        // Someone answered a privacy prompt after the last update had skipped the folder.
        let answered = crate::fsutil::answered_late();
        if dev_due || other_due || config_changed || answered || last_update.elapsed() >= o.every {
            if crate::schedule::clean_running() && held_since.get_or_insert_with(Instant::now).elapsed() < CLEAN_HOLD {
                continue;
            }
            held_since = None;
            if config_changed {
                config_mtime = config_now;
                if let Err(e) = ctx.reload() {
                    emit(o.json, json!({"event": "error", "message": e.to_string()}), &format!("config: {}", e));
                }
            }
            if changed > 0 {
                emit(o.json, json!({"event": "changed", "paths": changed}), &format!("{} folders changed", changed));
            }
            known = update(ctx, o, changed);
            last_update = Instant::now();
            first_dev = None;
            other = false;
            changed = 0;
        }
    }
}

/// Updates and saves the report; returns the item paths outside dev folders worth watching.
fn update(ctx: &Ctx, o: &WatchOptions, _changed: usize) -> HashSet<PathBuf> {
    let t = Instant::now();
    // One scan at a time: a scan the app or a schedule ran meanwhile serves.
    let (r, incremental, known, lock) = match scan::scan_turn(true) {
        scan::ScanTurn::Done(r) => {
            let known = scan::load_index().map(|i| scan::watched_non_dev(&i.raws)).unwrap_or_default();
            (r, true, known, None)
        }
        scan::ScanTurn::Go(lock) => {
            // Nobody waits on these: they follow what changes, at background priority.
            let opts = ScanOptions { background: true, ..Default::default() };
            let (r, incremental, known) = scan::scan_for_watch(&ctx.cfg, &ctx.cat, &opts);
            if let Err(e) = scan::save_report(&r) {
                emit(o.json, json!({"event": "error", "message": e.to_string()}), &format!("could not save the report: {}", e));
            }
            (r, incremental, known, Some(lock))
        }
    };
    drop(lock);
    let took = t.elapsed().as_millis() as u64;
    emit(
        o.json,
        json!({
            "event": "report",
            "generated_at": r.scanned_at,
            "took_ms": took,
            "incremental": incremental,
            "items": r.items.len(),
            "total_bytes": r.total_bytes,
            "free": r.disk.free,
        }),
        &format!(
            "{} updated in {:.1}s{} · {} tracked · {} free",
            clock(now()),
            took as f64 / 1000.0,
            if incremental { "" } else { " (full walk)" },
            bytes(r.total_bytes),
            bytes(r.disk.free)
        ),
    );
    known
}

fn is_dev_due(first_dev: Option<Instant>, last_dev: Instant, last_update: Instant, debounce: Duration) -> bool {
    first_dev.map_or(false, |f| (last_dev.elapsed() >= debounce && last_update.elapsed() >= DEV_GAP) || f.elapsed() >= MAX_WAIT)
}

fn has_private_alias(p: &Path) -> bool {
    let s = p.to_string_lossy();
    s.starts_with("/private/var/") || s.starts_with("/private/tmp/")
}

fn path_in_prefix(p: &Path, prefix: &Path) -> bool {
    p.starts_with(prefix) || (has_private_alias(p) && scan::path_forms(p).iter().any(|f| f.starts_with(prefix)))
}

fn path_in_any(p: &Path, roots: &[PathBuf]) -> bool {
    roots.iter().any(|r| p.starts_with(r)) || (has_private_alias(p) && scan::path_forms(p).iter().any(|f| roots.iter().any(|r| f.starts_with(r))))
}

fn emit(json: bool, v: Value, human: &str) {
    use std::io::Write;
    if json {
        println!("{}", v);
    } else {
        println!("{}", human);
    }
    let _ = std::io::stdout().flush();
}

/// Local wall-clock time as HH:MM:SS.
fn clock(secs: i64) -> String {
    let tm = crate::util::local_tm(secs);
    format!("{:02}:{:02}:{:02}", tm.tm_hour, tm.tm_min, tm.tm_sec)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dev_due_fires_after_debounce_when_quiet() {
        let now = Instant::now();
        let debounce = Duration::from_secs(2);
        let last_update = now.checked_sub(Duration::from_secs(30)).unwrap();
        let first = now.checked_sub(Duration::from_secs(3)).unwrap();
        let last = now.checked_sub(Duration::from_secs(3)).unwrap();
        assert!(is_dev_due(Some(first), last, last_update, debounce));
    }

    #[test]
    fn dev_due_throttles_back_to_back_churn_until_dev_gap() {
        let now = Instant::now();
        let debounce = Duration::from_secs(2);
        let last_update = now.checked_sub(Duration::from_secs(5)).unwrap();
        let first = now.checked_sub(Duration::from_secs(4)).unwrap();
        let last = now.checked_sub(Duration::from_secs(3)).unwrap();
        assert!(!is_dev_due(Some(first), last, last_update, debounce));

        let older_update = now.checked_sub(DEV_GAP + Duration::from_secs(1)).unwrap();
        assert!(is_dev_due(Some(first), last, older_update, debounce));
    }

    #[test]
    fn dev_due_still_respects_max_wait_during_continuous_writes() {
        let now = Instant::now();
        let debounce = Duration::from_secs(2);
        let last_update = now.checked_sub(Duration::from_secs(35)).unwrap();
        let first = now.checked_sub(MAX_WAIT + Duration::from_secs(1)).unwrap();
        // Writing right now (0s quiet), but waited longer than MAX_WAIT.
        assert!(is_dev_due(Some(first), now, last_update, debounce));
    }
}
