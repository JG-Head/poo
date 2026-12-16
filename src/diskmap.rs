//! What the rest of the disk holds: the space a scan doesn't explain ("Other files" in the
//! app), measured by area (apps, app data, mail, photos, documents, caches...) plus the
//! macOS volumes, so the grey part of the disk bar has names. Read-only: it only sizes
//! folders, with the same walker (and the same care for protected folders) as a scan.

use crate::config::state_dir;
use crate::fsutil::SizeCtx;
use crate::model::Report;
use crate::util::{home, now};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Part {
    pub path: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Area {
    pub id: String,
    pub name: String,
    pub bytes: u64,
    /// Of `bytes`, what is shared with APFS clones elsewhere (counted there too).
    pub shared: u64,
    /// Of `bytes`, what the last scan tracks (it shows up in Poo's own buckets).
    pub tracked: u64,
    /// Biggest folders inside, biggest first.
    pub top: Vec<Part>,
    /// Some of it was skipped (protected folders without Full Disk Access): it is bigger.
    #[serde(default)]
    pub partial: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Volume {
    pub role: String,
    pub name: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiskMap {
    pub at: i64,
    pub total: u64,
    pub used: u64,
    pub free: u64,
    /// macOS's own volumes (System, Preboot, Recovery, VM, Update) in the same container.
    pub system: Vec<Volume>,
    #[serde(default)]
    pub update: Option<crate::osupdate::PendingUpdate>,
    /// What the Data volume (your files, apps and settings) holds.
    pub data_used: u64,
    pub areas: Vec<Area>,
    /// Data volume space no area explains: other users, protected system data, local
    /// snapshots, folders macOS doesn't let Poo read.
    pub unmeasured: u64,
    /// Folders skipped because reading them would ask for permission (no Full Disk Access).
    #[serde(default)]
    pub skipped: Vec<String>,
    pub seconds: f64,
}

pub fn path() -> PathBuf {
    state_dir().join("disk-map.json")
}

pub fn load() -> Option<DiskMap> {
    let mut map: DiskMap = serde_json::from_slice(&std::fs::read(path()).ok()?).ok()?;
    map.update = crate::osupdate::pending();
    Some(map)
}

/// (id, name, paths). Home and ~/Library folders not named here go to "library" and "home".
fn named_areas(h: &Path) -> Vec<(&'static str, &'static str, Vec<PathBuf>)> {
    let l = h.join("Library");
    let user_dir = crate::util::darwin_user_cache_dir().and_then(|c| c.parent().map(Path::to_path_buf));
    let mut caches = vec![l.join("Caches")];
    caches.extend(user_dir);
    vec![
        ("apps", "Apps", vec![PathBuf::from("/Applications"), h.join("Applications")]),
        ("app_data", "App data", vec![l.join("Application Support")]),
        ("containers", "App containers", vec![l.join("Containers"), l.join("Group Containers")]),
        ("mail", "Mail and Messages", vec![l.join("Mail"), l.join("Messages")]),
        ("media", "Photos, music and video", vec![h.join("Pictures"), h.join("Movies"), h.join("Music")]),
        ("documents", "Documents and downloads", vec![h.join("Documents"), h.join("Desktop"), h.join("Downloads"), l.join("Mobile Documents")]),
        ("caches", "Caches and temporary files", caches),
        ("shared", "Shared Library", vec![PathBuf::from("/Library")]),
        ("tools", "Homebrew and other tools", vec![PathBuf::from("/opt"), PathBuf::from("/usr/local")]),
        ("system_data", "System data", vec![PathBuf::from("/private/var/db"), PathBuf::from("/private/var/vm"), PathBuf::from("/private/var/log")]),
    ]
}

/// Children of `dir` not in `taken`, as paths.
fn rest_of(dir: &Path, taken: &HashSet<PathBuf>) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| !taken.contains(p)).collect())
        .unwrap_or_default()
}

/// All areas with their paths, the "rest of" ones included.
pub fn areas(h: &Path) -> Vec<(String, String, Vec<PathBuf>, bool)> {
    let named = named_areas(h);
    let taken: HashSet<PathBuf> = named.iter().flat_map(|(_, _, p)| p.iter().cloned()).chain([h.join("Library")]).collect();
    let mut out: Vec<(String, String, Vec<PathBuf>, bool)> = named.into_iter().map(|(i, n, p)| (i.to_string(), n.to_string(), p, false)).collect();
    out.push(("library".into(), "Rest of your Library".into(), rest_of(&h.join("Library"), &taken), true));
    out.push(("home".into(), "Other folders in your home".into(), rest_of(h, &taken), true));
    out
}

/// Bytes of the last scan's items under any of `paths` (items' own bytes are disjoint).
fn tracked(r: Option<&Report>, paths: &[PathBuf]) -> u64 {
    let Some(r) = r else { return 0 };
    let roots: Vec<String> = paths.iter().map(|p| p.to_string_lossy().to_string()).collect();
    r.items
        .iter()
        .filter(|i| !i.path.contains("://"))
        .filter(|i| roots.iter().any(|root| i.path == *root || i.path.strip_prefix(root.as_str()).is_some_and(|rest| rest.starts_with('/'))))
        .map(|i| i.bytes)
        .sum()
}

fn measure_area(ctx: &SizeCtx, paths: &[PathBuf], rest: bool) -> (u64, u64, Vec<Part>) {
    let none = HashSet::new();
    let (mut bytes, mut frees) = (0u64, 0u64);
    let mut top: Vec<Part> = vec![];
    for p in paths {
        let Some((s, children)) = ctx.size_path(p, &none) else { continue };
        bytes += s.bytes;
        frees += s.frees;
        if rest {
            // A "rest of" area: its paths are the folders worth naming.
            top.push(Part { path: p.to_string_lossy().to_string(), bytes: s.bytes });
        } else {
            top.extend(children.into_iter().map(|c| Part { path: p.join(&c.name).to_string_lossy().to_string(), bytes: c.bytes }));
        }
    }
    top.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    top.retain(|p| p.bytes >= 50_000_000);
    top.truncate(6);
    (bytes, bytes.saturating_sub(frees), top)
}

pub fn measure(report: Option<&Report>) -> DiskMap {
    let start = std::time::Instant::now();
    let h = home();
    let list = areas(&h);
    let ctx = SizeCtx::default();
    let mut measured: Vec<(usize, (u64, u64, Vec<Part>))> = std::thread::scope(|s| {
        let handles: Vec<_> = list.iter().enumerate().map(|(i, (_, _, paths, rest))| (i, s.spawn(|| measure_area(&ctx, paths, *rest)))).collect();
        handles.into_iter().map(|(i, h)| (i, h.join().unwrap_or_default())).collect()
    });
    measured.sort_by_key(|(i, _)| *i);
    let skipped: Vec<PathBuf> = crate::fsutil::held_back_folders().into_iter().chain(crate::fsutil::blocked_folders()).collect();
    let mut areas: Vec<Area> = list
        .iter()
        .zip(measured)
        .map(|((id, name, paths, _), (_, (bytes, shared, top)))| Area {
            id: id.clone(),
            name: name.clone(),
            bytes,
            shared,
            tracked: tracked(report, paths).min(bytes),
            top,
            partial: skipped.iter().any(|s| paths.iter().any(|p| s.starts_with(p) || p.starts_with(s))),
        })
        .filter(|a| a.bytes > 0 || a.partial)
        .collect();
    areas.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    let disk = crate::fsutil::disk_info(&h);
    let (system, data_used) = volumes(&h);
    let data_used = data_used.unwrap_or_else(|| disk.used.saturating_sub(system.iter().map(|v| v.bytes).sum()));
    let counted: u64 = areas.iter().map(|a| a.bytes - a.shared).sum();
    DiskMap {
        at: now(),
        total: disk.total,
        used: disk.used,
        free: disk.free,
        system,
        update: crate::osupdate::pending(),
        data_used,
        unmeasured: data_used.saturating_sub(counted),
        areas,
        skipped: skipped.iter().map(|p| p.to_string_lossy().to_string()).collect(),
        seconds: start.elapsed().as_secs_f64(),
    }
}

pub fn save(m: &DiskMap) -> anyhow::Result<()> {
    std::fs::create_dir_all(state_dir())?;
    let tmp = path().with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(m)?)?;
    std::fs::rename(tmp, path())?;
    Ok(())
}

/// The other volumes in the home volume's APFS container, and the Data volume's own use.
fn volumes(h: &Path) -> (Vec<Volume>, Option<u64>) {
    let Some(dev) = device_of(h) else { return (vec![], None) };
    let Ok(o) = std::process::Command::new("/usr/sbin/diskutil").args(["apfs", "list", "-plist"]).output() else { return (vec![], None) };
    let Ok(v) = plist::Value::from_reader_xml(o.stdout.as_slice()) else { return (vec![], None) };
    parse_volumes(&v, &dev)
}

fn parse_volumes(v: &plist::Value, dev: &str) -> (Vec<Volume>, Option<u64>) {
    let containers = v.as_dictionary().and_then(|d| d.get("Containers")).and_then(|c| c.as_array());
    for c in containers.into_iter().flatten() {
        let vols: Vec<&plist::Dictionary> = c.as_dictionary().and_then(|d| d.get("Volumes")).and_then(|v| v.as_array()).into_iter().flatten().filter_map(|v| v.as_dictionary()).collect();
        let id = |d: &plist::Dictionary| d.get("DeviceIdentifier").and_then(|x| x.as_string()).unwrap_or("").to_string();
        if !vols.iter().any(|d| id(d) == dev) {
            continue;
        }
        let used = |d: &plist::Dictionary| d.get("CapacityInUse").and_then(|x| x.as_unsigned_integer()).unwrap_or(0);
        let role = |d: &plist::Dictionary| {
            d.get("Roles").and_then(|r| r.as_array()).and_then(|r| r.first()).and_then(|r| r.as_string()).unwrap_or("").to_string()
        };
        let data = vols.iter().find(|d| id(d) == dev).map(|d| used(d));
        let mut out: Vec<Volume> = vols
            .iter()
            .filter(|d| id(d) != dev && ["System", "Preboot", "Recovery", "VM", "Update"].contains(&role(d).as_str()))
            .map(|d| Volume { role: role(d), name: d.get("Name").and_then(|x| x.as_string()).unwrap_or("").to_string(), bytes: used(d) })
            .filter(|v| v.bytes > 0)
            .collect();
        out.sort_by(|a, b| b.bytes.cmp(&a.bytes));
        return (out, data);
    }
    (vec![], None)
}

/// "disk3s5" for the volume holding `p`.
fn device_of(p: &Path) -> Option<String> {
    use std::ffi::CStr;
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(p.as_os_str().as_bytes()).ok()?;
    let mut s: libc::statfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statfs(c.as_ptr(), &mut s) } != 0 {
        return None;
    }
    let from = unsafe { CStr::from_ptr(s.f_mntfromname.as_ptr()) }.to_string_lossy().to_string();
    Some(from.trim_start_matches("/dev/").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rest_areas_leave_out_named_folders() {
        let tmp = std::env::temp_dir().join(format!("poo-diskmap-{}", std::process::id()));
        for d in ["Library/Caches", "Library/Application Support", "Library/Preferences", "Documents", "dev", ".cache"] {
            std::fs::create_dir_all(tmp.join(d)).unwrap();
        }
        let a = areas(&tmp);
        let get = |id: &str| a.iter().find(|x| x.0 == id).unwrap().2.clone();
        assert_eq!(get("library"), vec![tmp.join("Library/Preferences")]);
        let mut home = get("home");
        home.sort();
        assert_eq!(home, vec![tmp.join(".cache"), tmp.join("dev")]);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn reads_the_container_of_the_data_volume() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>Containers</key><array>
          <dict><key>Volumes</key><array>
            <dict><key>DeviceIdentifier</key><string>disk9s1</string><key>Roles</key><array><string>Data</string></array><key>CapacityInUse</key><integer>5</integer></dict>
          </array></dict>
          <dict><key>Volumes</key><array>
            <dict><key>DeviceIdentifier</key><string>disk3s1</string><key>Name</key><string>Macintosh HD</string><key>Roles</key><array><string>System</string></array><key>CapacityInUse</key><integer>100</integer></dict>
            <dict><key>DeviceIdentifier</key><string>disk3s5</string><key>Roles</key><array><string>Data</string></array><key>CapacityInUse</key><integer>900</integer></dict>
            <dict><key>DeviceIdentifier</key><string>disk3s2</string><key>Name</key><string>Preboot</string><key>Roles</key><array><string>Preboot</string></array><key>CapacityInUse</key><integer>200</integer></dict>
            <dict><key>DeviceIdentifier</key><string>disk3s7</string><key>Name</key><string>Other</string><key>Roles</key><array></array><key>CapacityInUse</key><integer>50</integer></dict>
          </array></dict>
        </array></dict></plist>"#;
        let v = plist::Value::from_reader_xml(xml.as_bytes()).unwrap();
        let (vols, data) = parse_volumes(&v, "disk3s5");
        assert_eq!(data, Some(900));
        assert_eq!(vols.iter().map(|v| (v.role.as_str(), v.bytes)).collect::<Vec<_>>(), vec![("Preboot", 200), ("System", 100)]);
        let (none, nodata) = parse_volumes(&v, "disk1s1");
        assert!(none.is_empty() && nodata.is_none());
    }
}
