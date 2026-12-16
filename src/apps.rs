//! Installed apps nobody opens any more, and uninstalling one: the app and what it keeps in
//! ~/Library go to the Trash, where they can be put back until the Trash is emptied.
//!
//! When an app was last used comes from Spotlight (kMDItemLastUsedDate), which macOS does not
//! always record, and from the newest change in the app's own Library folders (caches,
//! preferences, window state), which an app touches whenever it runs. An app with neither is
//! judged by when it was installed.

use crate::util::{home, now, tilde};
use serde::Serialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Debug, Clone, Serialize)]
pub struct Leftover {
    pub path: String,
    pub bytes: u64,
    /// Data the app made (Application Support, its container), not caches or settings.
    pub data: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct App {
    pub name: String,
    pub path: String,
    pub bundle_id: Option<String>,
    pub version: Option<String>,
    /// Last sign of use (unix seconds): Spotlight's last-used date or the newest change in
    /// its Library folders.
    pub last_used: Option<i64>,
    /// When it was installed, from Spotlight.
    pub added: Option<i64>,
    /// Days since it was last used (or installed, when it never was).
    pub unused_days: Option<i64>,
    pub bytes: u64,
    pub leftovers: Vec<Leftover>,
    pub leftovers_bytes: u64,
    /// Installed from the App Store: it can be downloaded again there.
    pub app_store: bool,
    pub running: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Uninstalled {
    pub app: String,
    pub trashed: Vec<String>,
    pub bytes: u64,
    pub skipped: Vec<Skipped>,
    pub dry_run: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Skipped {
    pub path: String,
    pub error: String,
}

/// Where apps are installed: the top of each, and one folder down (`/Applications/Adobe X/`).
fn roots() -> Vec<PathBuf> {
    vec![PathBuf::from("/Applications"), home().join("Applications")]
}

/// Bundle ids Poo never offers to uninstall.
fn protected_id(id: &str) -> bool {
    id.starts_with("com.apple.") || id.starts_with("com.morajabi.poo")
}

fn installed() -> Vec<PathBuf> {
    let mut out = vec![];
    for root in roots() {
        let Ok(rd) = std::fs::read_dir(&root) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let Ok(md) = std::fs::symlink_metadata(&p) else { continue };
            if !md.is_dir() {
                continue;
            }
            if p.extension().map_or(false, |x| x == "app") {
                out.push(p);
            } else if let Ok(sub) = std::fs::read_dir(&p) {
                for e in sub.flatten() {
                    let q = e.path();
                    if q.extension().map_or(false, |x| x == "app") && std::fs::symlink_metadata(&q).map_or(false, |m| m.is_dir()) {
                        out.push(q);
                    }
                }
            }
        }
    }
    out.sort();
    out
}

struct Info {
    id: Option<String>,
    name: String,
    version: Option<String>,
}

fn info(app: &Path) -> Info {
    let fallback = app.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let Ok(v) = plist::Value::from_file(app.join("Contents/Info.plist")) else {
        return Info { id: None, name: fallback, version: None };
    };
    let d = v.as_dictionary();
    let get = |k: &str| d.and_then(|d| d.get(k)).and_then(|v| v.as_string()).map(str::to_string);
    Info {
        id: get("CFBundleIdentifier"),
        name: fallback,
        version: get("CFBundleShortVersionString").or_else(|| get("CFBundleVersion")),
    }
}

/// What an app keeps in ~/Library: its bundle id in the usual places, and its name in
/// Application Support and Logs. Group containers are shared with other apps and stay.
pub fn leftover_paths(id: &str, name: &str) -> Vec<(PathBuf, bool)> {
    let lib = home().join("Library");
    let mut v = vec![
        (lib.join("Caches").join(id), false),
        (lib.join("HTTPStorages").join(id), false),
        (lib.join("WebKit").join(id), false),
        (lib.join("Logs").join(id), false),
        (lib.join("Saved Application State").join(format!("{}.savedState", id)), false),
        (lib.join("Preferences").join(format!("{}.plist", id)), false),
        (lib.join("Application Scripts").join(id), false),
        (lib.join("Application Support").join(id), true),
        (lib.join("Containers").join(id), true),
    ];
    if !name.is_empty() && !name.contains('/') && name != "." && name != ".." {
        v.push((lib.join("Logs").join(name), false));
        v.push((lib.join("Application Support").join(name), true));
    }
    v
}

/// Allocated size of a file or folder, without following links.
pub fn du(p: &Path) -> u64 {
    use std::os::unix::fs::MetadataExt;
    let mut total = 0;
    let mut stack = vec![p.to_path_buf()];
    let mut seen = HashSet::new();
    while let Some(q) = stack.pop() {
        let Ok(md) = std::fs::symlink_metadata(&q) else { continue };
        if md.nlink() > 1 && !md.is_dir() && !seen.insert((md.dev(), md.ino())) {
            continue;
        }
        total += md.blocks() * 512;
        if md.is_dir() {
            if let Ok(rd) = std::fs::read_dir(&q) {
                stack.extend(rd.flatten().map(|e| e.path()));
            }
        }
    }
    total
}

fn mtime(p: &Path) -> Option<i64> {
    let md = std::fs::symlink_metadata(p).ok()?;
    Some(md.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64)
}

/// `2026-11-02 10:22:33 +0000` as unix seconds.
pub fn parse_md_date(s: &str) -> Option<i64> {
    let s = s.trim();
    let (date, rest) = s.split_once(' ')?;
    let (time, zone) = rest.split_once(' ').unwrap_or((rest, "+0000"));
    let d: Vec<i64> = date.split('-').map(|x| x.parse().ok()).collect::<Option<_>>()?;
    let t: Vec<i64> = time.split(':').map(|x| x.parse().ok()).collect::<Option<_>>()?;
    if d.len() != 3 || t.len() != 3 {
        return None;
    }
    let (y, m, day) = (d[0], d[1], d[2]);
    // Days from 1970-01-01 (Howard Hinnant's civil algorithm).
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = if y2 >= 0 { y2 } else { y2 - 399 } / 400;
    let yoe = y2 - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    let sign = if zone.starts_with('-') { -1 } else { 1 };
    let z = zone.trim_start_matches(['+', '-']);
    let off = if z.len() == 4 { z[..2].parse::<i64>().ok()? * 3600 + z[2..].parse::<i64>().ok()? * 60 } else { 0 };
    Some(days * 86400 + t[0] * 3600 + t[1] * 60 + t[2] - sign * off)
}

/// One Spotlight attribute for many files, in their order.
pub(crate) fn spotlight(attr: &str, paths: &[PathBuf]) -> Vec<Option<i64>> {
    if paths.is_empty() {
        return vec![];
    }
    let out = std::process::Command::new("mdls").args(["-raw", "-nullMarker", "(null)", "-name", attr]).args(paths).output();
    let Ok(out) = out else { return vec![None; paths.len()] };
    let vals: Vec<Option<i64>> = out.stdout.split(|b| *b == 0).map(|v| parse_md_date(&String::from_utf8_lossy(v))).collect();
    if vals.len() < paths.len() {
        return vec![None; paths.len()];
    }
    vals.into_iter().take(paths.len()).collect()
}

/// Whether an app counts as unused: no sign of use for `days`, or never used and installed
/// that long ago.
pub fn unused_days(last_used: Option<i64>, added: Option<i64>, now: i64) -> Option<i64> {
    last_used.or(added).map(|t| ((now - t) / 86400).max(0))
}

/// Installed apps, Apple's and Poo aside. With `days`, only those unused that long, sized;
/// without, all of them, sized too.
pub fn list(days: Option<i64>) -> Vec<App> {
    let paths: Vec<PathBuf> = installed()
        .into_iter()
        .filter(|p| info(p).id.as_deref().map_or(true, |id| !protected_id(id)))
        .collect();
    let used = spotlight("kMDItemLastUsedDate", &paths);
    let added = spotlight("kMDItemDateAdded", &paths);
    let running = crate::idle::running_exes();
    let t = now();
    let mut out = vec![];
    for (n, p) in paths.iter().enumerate() {
        let i = info(p);
        let left: Vec<(PathBuf, bool)> = i
            .id
            .as_deref()
            .map(|id| leftover_paths(id, &i.name))
            .unwrap_or_default()
            .into_iter()
            .filter(|(q, _)| std::fs::symlink_metadata(q).is_ok())
            .collect();
        let is_running = running.iter().any(|e| e.starts_with(p));
        let touched = left.iter().filter_map(|(q, _)| mtime(q)).max();
        let last = if is_running { Some(t) } else { [used[n], touched].into_iter().flatten().max() };
        let unused = unused_days(last, added[n], t);
        if let Some(d) = days {
            if is_running || unused.map_or(true, |u| u < d) {
                continue;
            }
        }
        let leftovers: Vec<Leftover> = left.iter().map(|(q, data)| Leftover { path: tilde(q), bytes: du(q), data: *data }).collect();
        out.push(App {
            name: i.name,
            path: p.to_string_lossy().to_string(),
            bundle_id: i.id,
            version: i.version,
            last_used: last,
            added: added[n],
            unused_days: unused,
            bytes: du(p),
            leftovers_bytes: leftovers.iter().map(|l| l.bytes).sum(),
            leftovers,
            app_store: p.join("Contents/_MASReceipt").exists(),
            running: is_running,
        });
    }
    out.sort_by(|a, b| (b.bytes + b.leftovers_bytes).cmp(&(a.bytes + a.leftovers_bytes)));
    out
}

/// Checks that `p` is an app Poo may uninstall, and returns its canonical path.
pub fn check(p: &Path) -> Result<PathBuf, String> {
    let md = std::fs::symlink_metadata(p).map_err(|_| format!("{} not found", p.display()))?;
    if md.file_type().is_symlink() || !md.is_dir() || p.extension().map_or(true, |x| x != "app") {
        return Err(format!("{} is not an app", p.display()));
    }
    let c = std::fs::canonicalize(p).map_err(|e| e.to_string())?;
    let inside = roots().iter().any(|r| {
        let r = std::fs::canonicalize(r).unwrap_or_else(|_| r.clone());
        c.parent() == Some(r.as_path()) || c.parent().and_then(Path::parent) == Some(r.as_path())
    });
    if !inside {
        return Err(format!("{} is not in Applications", p.display()));
    }
    let i = info(&c);
    if i.id.as_deref().map_or(false, protected_id) {
        return Err(format!("{} is part of macOS or Poo", i.name));
    }
    if crate::idle::running_exes().iter().any(|e| e.starts_with(&c)) {
        return Err(format!("{} is open: quit it first", i.name));
    }
    Ok(c)
}

/// Moves an app and its Library leftovers to the Trash. `keep_data` leaves Application
/// Support and its container where they are.
pub fn uninstall(p: &Path, keep_data: bool, dry_run: bool) -> Result<Uninstalled, String> {
    let app = check(p)?;
    let i = info(&app);
    let mut targets = vec![app.clone()];
    if let Some(id) = &i.id {
        for (q, data) in leftover_paths(id, &i.name) {
            if (data && keep_data) || std::fs::symlink_metadata(&q).is_err() {
                continue;
            }
            // Only real folders and files under ~/Library, never through a link.
            if std::fs::symlink_metadata(&q).map_or(true, |m| m.file_type().is_symlink()) {
                continue;
            }
            targets.push(q);
        }
    }
    let mut out = Uninstalled { app: i.name.clone(), trashed: vec![], bytes: 0, skipped: vec![], dry_run };
    for (n, t) in targets.iter().enumerate() {
        let size = du(t);
        let r = if dry_run { Ok(()) } else { crate::clean::trash_path(t) };
        match r {
            Ok(()) => {
                out.trashed.push(tilde(t));
                out.bytes += size;
            }
            Err(e) if n == 0 => {
                let hint = if e.contains("ermission") { ". Drag it to the Trash in Finder instead (it needs an administrator)" } else { "" };
                return Err(format!("{}{}", e, hint));
            }
            Err(e) => out.skipped.push(Skipped { path: tilde(t), error: e }),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spotlight_dates_parse() {
        assert_eq!(parse_md_date("1970-01-01 00:00:00 +0000"), Some(0));
        assert_eq!(parse_md_date("2026-12-14 05:57:26 +0000"), Some(1_797_227_846));
        assert_eq!(parse_md_date("2026-12-14 06:57:26 +0100"), Some(1_797_227_846));
        assert_eq!(parse_md_date("(null)"), None);
    }

    #[test]
    fn unused_counts_from_last_use_or_install() {
        let day = 86400;
        assert_eq!(unused_days(Some(100 * day), Some(10 * day), 130 * day), Some(30));
        assert_eq!(unused_days(None, Some(10 * day), 130 * day), Some(120));
        assert_eq!(unused_days(None, None, 130 * day), None);
    }

    #[test]
    fn leftovers_never_include_group_containers_or_odd_names() {
        let v = leftover_paths("com.example.App", "App");
        assert!(v.iter().all(|(p, _)| !p.to_string_lossy().contains("Group Containers")));
        assert!(v.iter().any(|(p, data)| p.ends_with("Containers/com.example.App") && *data));
        assert!(v.iter().any(|(p, data)| p.ends_with("Caches/com.example.App") && !*data));
        assert!(leftover_paths("com.example.App", "..").iter().all(|(p, _)| !p.ends_with("Application Support/..")));
    }

    #[test]
    fn only_apps_in_applications_can_be_uninstalled() {
        assert!(check(Path::new("/System/Applications/Calculator.app")).is_err());
        assert!(check(Path::new("/tmp")).is_err());
        assert!(check(Path::new("/Applications/Safari.app")).is_err());
    }
}
