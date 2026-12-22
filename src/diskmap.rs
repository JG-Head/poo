//! What the rest of the disk holds: the space a scan doesn't explain ("Other files" in the
//! app), measured by area (apps, app data, mail, photos, documents, caches...) plus the
//! macOS volumes, so the grey part of the disk bar has names. Read-only: it only sizes
//! folders, with the same walker (and the same care for protected folders) as a scan.

use crate::config::state_dir;
use crate::fsutil::{self, SizeCtx};
use crate::model::Report;
use crate::util::{home, now};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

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
    if !std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir()) || !fsutil::readable_without_blocking(dir) {
        return vec![];
    }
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
    r.items
        .iter()
        .filter(|i| !i.path.contains("://"))
        .filter(|i| paths.iter().any(|root| Path::new(&i.path).starts_with(root)))
        .map(|i| i.bytes)
        .sum()
}

#[derive(Debug, Serialize)]
pub struct FolderChild {
    pub name: String,
    pub path: String,
    pub bytes: u64,
    pub tracked: u64,
    pub dir: bool,
}

#[derive(Debug, Serialize)]
pub struct Folder {
    pub path: Option<String>,
    pub bytes: u64,
    pub shared: u64,
    pub tracked: u64,
    pub partial: bool,
    pub children: Vec<FolderChild>,
    pub other_bytes: u64,
    pub other_count: usize,
}

pub fn drill_area(id: &str, report: Option<&Report>) -> anyhow::Result<Folder> {
    let (_, _, paths, rest) = areas(&home()).into_iter()
        .find(|(area, _, _, _)| area == id)
        .ok_or_else(|| anyhow::anyhow!("unknown disk area `{id}`"))?;
    Ok(measure_folder(None, &paths, rest, report))
}

pub fn drill_path(path: &Path, report: Option<&Report>) -> anyhow::Result<Folder> {
    anyhow::ensure!(path.is_absolute(), "disk path must be an absolute folder");
    anyhow::ensure!(!path.components().any(|c| c == Component::ParentDir), "disk path cannot contain '..'");
    let mut resolved = PathBuf::new();
    for component in path.components() {
        resolved.push(component.as_os_str());
        let md = std::fs::symlink_metadata(&resolved)
            .map_err(|e| anyhow::anyhow!("{}: {e}", resolved.display()))?;
        anyhow::ensure!(md.is_dir(), "{} is not a folder", resolved.display());
        // Use the on-disk spelling before checking the privacy guard on case-insensitive disks.
        resolved = resolved.canonicalize()?;
        if let Ok(relative) = resolved.strip_prefix("/System/Volumes/Data") {
            if !relative.as_os_str().is_empty() {
                let primary = Path::new("/").join(relative);
                if std::fs::symlink_metadata(&primary).is_ok_and(|m| m.dev() == md.dev() && m.ino() == md.ino()) {
                    resolved = primary;
                }
            }
        }
        if !fsutil::readable_without_blocking(&resolved) {
            // The guard covers the whole branch, including descendants of this folder.
            let mut folder = measure_folder(Some(path), &[], false, report);
            folder.partial = true;
            return Ok(folder);
        }
    }
    Ok(measure_folder(Some(&resolved), std::slice::from_ref(&resolved), false, report))
}

fn measure_folder(path: Option<&Path>, paths: &[PathBuf], rest: bool, report: Option<&Report>) -> Folder {
    let ctx = SizeCtx::default();
    let alternate_home = Path::new("/System/Volumes/Data").join(home().strip_prefix("/").unwrap_or(Path::new("")));
    let skip_alias = paths.iter().any(|p| p.starts_with("/System/Volumes/Data") && alternate_home.starts_with(p));
    let exclude = if skip_alias { HashSet::from([alternate_home]) } else { HashSet::new() };
    let (mut bytes, mut frees) = (0, 0);
    let mut children = Vec::new();
    for p in paths {
        let Ok(md) = std::fs::symlink_metadata(p) else { continue };
        if rest {
            let Some((s, _)) = ctx.size_path(p, &exclude) else { continue };
            bytes += s.bytes;
            frees += s.frees;
            children.push((p.clone(), s.bytes, md.is_dir()));
        } else if md.is_dir() {
            let entries = fsutil::read_entries(p);
            let (s, parts) = ctx.size_entries(&entries, md.dev(), &exclude);
            bytes += s.bytes + md.blocks() * 512;
            frees += s.frees + md.blocks() * 512;
            let types: HashMap<_, _> = entries.iter().map(|e| (e.name.as_str(), e.is_dir && !e.is_symlink)).collect();
            children.extend(parts.into_iter().map(|c| {
                let dir = types.get(c.name.as_str()).copied().unwrap_or(false);
                (p.join(c.name), c.bytes, dir)
            }));
        }
    }
    children.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let other_count = children.len().saturating_sub(60);
    children.truncate(60);
    let other_bytes = bytes - children.iter().map(|(_, b, _)| b).sum::<u64>();
    let children = children.into_iter().map(|(path, bytes, dir)| FolderChild {
        name: path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned(),
        tracked: tracked(report, std::slice::from_ref(&path)).min(bytes),
        path: path.to_string_lossy().into_owned(),
        bytes,
        dir,
    }).collect();
    Folder {
        path: path.map(|p| p.to_string_lossy().into_owned()),
        bytes,
        shared: bytes.saturating_sub(frees),
        tracked: tracked(report, paths).min(bytes),
        partial: skip_alias || partly_readable(paths, &skipped_folders()),
        children,
        other_bytes,
        other_count,
    }
}

fn skipped_folders() -> Vec<PathBuf> {
    fsutil::held_back_folders().into_iter().chain(fsutil::blocked_folders()).collect()
}

fn partly_readable(paths: &[PathBuf], skipped: &[PathBuf]) -> bool {
    skipped.iter().any(|s| paths.iter().any(|p| s.starts_with(p) || p.starts_with(s)))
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
    let skipped = skipped_folders();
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
            partial: partly_readable(paths, &skipped),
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

/// Only APFS has containers to read: elsewhere there are no other volumes to list.
#[cfg(not(target_os = "macos"))]
fn device_of(_: &Path) -> Option<String> {
    None
}

/// "disk3s5" for the volume holding `p`.
#[cfg(target_os = "macos")]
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
    fn drill_down_accounts_for_blocks_and_caps_children() {
        let tmp = std::env::temp_dir().canonicalize().unwrap()
            .join(format!("poo-diskmap-folder-{}", std::process::id()));
        let folder = tmp.join("folder");
        let target = tmp.join("outside");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("large"), vec![1; 1024 * 1024]).unwrap();
        std::fs::create_dir(folder.join("nested")).unwrap();
        std::fs::write(folder.join("nested/file"), vec![1; 32768]).unwrap();
        std::os::unix::fs::symlink(&target, folder.join("link")).unwrap();

        let small = drill_path(&folder, None).unwrap();
        let link = small.children.iter().find(|c| c.name == "link").unwrap();
        assert!(!link.dir && link.bytes < 1024 * 1024);
        assert!(drill_path(&folder.join("link"), None).is_err());
        assert!(drill_path(&folder.join("link/large"), None).is_err());
        assert!(drill_path(&folder.join("missing"), None).is_err());
        assert!(drill_path(&folder.join("nested/file"), None).is_err());
        assert!(small.children.iter().any(|c| c.name == "nested" && c.dir));
        assert_eq!(small.other_bytes, std::fs::metadata(&folder).unwrap().blocks() * 512);

        for i in 0..65 {
            std::fs::write(folder.join(i.to_string()), vec![1; 4096]).unwrap();
        }
        let m = drill_path(&folder, None).unwrap();
        assert_eq!(m.children.len(), 60);
        assert_eq!(m.other_count, 7);
        assert!(m.children.windows(2).all(|pair| pair[0].bytes >= pair[1].bytes));
        assert_eq!(m.children.iter().map(|c| c.bytes).sum::<u64>() + m.other_bytes, m.bytes);
        assert!(m.bytes < 1024 * 1024);
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    #[test]
    fn drill_down_rejects_unknown_areas() {
        assert!(drill_area("not-an-area", None).is_err());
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
