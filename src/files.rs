//! Personal files are discovered and moved explicitly, outside the cleanup report.

use crate::catalog::{Catalog, Rule};
use crate::fsutil::{held_back, readable_without_blocking};
use crate::model::RuleKind;
use rayon::prelude::*;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};

const HOME_FOLDERS: &[&str] = &["Documents", "Desktop", "Downloads", "Movies", "Music", "Pictures"];
const CHUNK: usize = 64 * 1024;
pub const LARGE_MIN: u64 = 100_000_000;
pub const DUPLICATE_MIN: u64 = 10_000_000;
pub const TRASH_NOTE: &str = "Space is recovered after the Trash is emptied.";

#[derive(Serialize)]
pub struct PersonalFile {
    pub path: PathBuf,
    pub bytes: u64,
    pub modified: i64,
    pub last_used: i64,
    pub unused_days: i64,
    pub kind: &'static str,
    pub frees: u64,
    pub shares_space: bool,
}

#[derive(Serialize)]
pub struct Group {
    pub bytes: u64,
    pub files: Vec<PersonalFile>,
    /// Private bytes of the copies other than the first one.
    pub frees: u64,
}

#[derive(Serialize)]
pub struct Listing {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<PersonalFile>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub groups: Option<Vec<Group>>,
    pub skipped: BTreeSet<PathBuf>,
    pub min: u64,
    pub unused_days: Option<u64>,
    pub duplicates: bool,
}

#[derive(Serialize)]
pub struct Skipped {
    pub path: String,
    pub error: String,
}

#[derive(Serialize)]
pub struct TrashResult {
    pub trashed: Vec<PathBuf>,
    pub bytes: u64,
    pub skipped: Vec<Skipped>,
    pub dry_run: bool,
    pub read_only: bool,
    pub note: &'static str,
}

pub struct Roots {
    home: PathBuf,
    folders: Vec<PathBuf>,
    device: u64,
    artifacts: Vec<Rule>,
    managed_paths: Vec<globset::GlobMatcher>,
}

fn error(e: io::Error) -> String { e.to_string() }

fn extension(path: &Path) -> String {
    path.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase()
}

fn package_extension(path: &Path) -> bool {
    matches!(extension(path).as_str(),
        "photoslibrary" | "photolibrary" | "aplibrary" | "app" | "musiclibrary" | "tvlibrary"
        | "band" | "logicx" | "fcpbundle" | "imovielibrary" | "sparsebundle" | "bundle"
        | "pkg" | "mpkg" | "framework" | "plugin" | "appex" | "xcodeproj" | "xcworkspace"
        | "rtfd" | "scptd" | "playground" | "xcarchive" | "xcresult" | "vmwarevm" | "pvm")
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::c_void;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        static kCFURLIsPackageKey: *const c_void;
        fn CFURLCreateFromFileSystemRepresentation(a: *const c_void, bytes: *const u8, len: isize, dir: u8) -> *const c_void;
        fn CFURLCopyResourcePropertyForKey(url: *const c_void, key: *const c_void, value: *mut *const c_void, error: *mut *const c_void) -> u8;
        fn CFBooleanGetValue(value: *const c_void) -> u8;
        fn CFRelease(value: *const c_void);
    }

    pub fn is_package(path: &Path) -> bool {
        let path = path.as_os_str().as_bytes();
        unsafe {
            let url = CFURLCreateFromFileSystemRepresentation(std::ptr::null(), path.as_ptr(), path.len() as isize, 1);
            if url.is_null() { return false; }
            let mut value = std::ptr::null();
            let ok = CFURLCopyResourcePropertyForKey(url, kCFURLIsPackageKey, &mut value, std::ptr::null_mut());
            CFRelease(url);
            if ok == 0 || value.is_null() { return false; }
            let package = CFBooleanGetValue(value) != 0;
            CFRelease(value);
            package
        }
    }

    extern "C" {
        fn getiopolicy_np(kind: i32, scope: i32) -> i32;
        fn setiopolicy_np(kind: i32, scope: i32, policy: i32) -> i32;
    }

    // Keep opens from materializing a cloud file even if it changes after lstat.
    const MATERIALIZE_DATALESS: i32 = 3;
    const THREAD: i32 = 1;
    const OFF: i32 = 1;

    pub struct NoMaterialize(i32);
    impl NoMaterialize {
        pub fn new() -> std::io::Result<Self> {
            let previous = unsafe { getiopolicy_np(MATERIALIZE_DATALESS, THREAD) };
            if previous < 0 || unsafe { setiopolicy_np(MATERIALIZE_DATALESS, THREAD, OFF) } != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(Self(previous))
        }
    }
    impl Drop for NoMaterialize {
        fn drop(&mut self) { unsafe { setiopolicy_np(MATERIALIZE_DATALESS, THREAD, self.0); } }
    }
}

fn flags(_md: &Metadata) -> u32 {
    #[cfg(target_os = "macos")]
    { std::os::macos::fs::MetadataExt::st_flags(_md) }
    #[cfg(not(target_os = "macos"))]
    { 0 }
}

fn eligible(path: &Path, md: &Metadata, device: u64) -> Result<(), String> {
    const SF_DATALESS: u32 = 0x40000000;
    const UF_HIDDEN: u32 = 0x8000;

    if md.dev() != device { return Err("on another volume".into()); }
    if md.file_type().is_symlink() { return Err("symbolic link".into()); }
    if flags(md) & SF_DATALESS != 0 { return Err("cloud placeholder".into()); }
    if flags(md) & UF_HIDDEN != 0 || path.file_name().unwrap_or_default().as_encoded_bytes().starts_with(b".") {
        return Err("hidden".into());
    }
    if package_extension(path) { return Err("package".into()); }
    Ok(())
}

impl Roots {
    pub fn home(cat: &Catalog) -> Result<Self, String> {
        Self::new(&crate::util::home(), cat)
    }

    pub fn new(home: &Path, cat: &Catalog) -> Result<Self, String> {
        let home = fs::canonicalize(home).map_err(error)?;
        let md = fs::symlink_metadata(&home).map_err(error)?;
        if home.parent().is_none() || home.to_str().is_none() || !md.is_dir() {
            return Err("a home directory is required".into());
        }
        let mut artifacts = vec![];
        let mut managed_paths = vec![];
        for rule in &cat.rules {
            if !crate::catalog::is_core_rule(&rule.id) { continue; }
            match rule.kind {
                RuleKind::Artifact => {
                    let mut rule = rule.clone();
                    // A possible match is enough here. Don't open any marker files.
                    rule.contains.clear();
                    artifacts.push(rule);
                }
                RuleKind::Path => {
                    for path in &rule.paths {
                        let path = path.strip_prefix("~/").map_or_else(|| crate::util::expand(path), |p| home.join(p));
                        if let Ok(glob) = globset::GlobBuilder::new(&path.to_string_lossy()).literal_separator(true).build() {
                            managed_paths.push(glob.compile_matcher());
                        }
                    }
                }
                RuleKind::Provider => {}
            }
        }
        let folders = HOME_FOLDERS.iter().map(|name| home.join(name)).collect();
        Ok(Self { home, folders, device: md.dev(), artifacts, managed_paths })
    }

    fn folder_names(&self, path: &Path, siblings: &[String]) -> Result<Vec<String>, String> {
        if held_back(path) { return Err("folder access unavailable".into()); }
        let md = fs::symlink_metadata(path).map_err(error)?;
        eligible(path, &md, self.device)?;
        if !md.is_dir() { return Err("not a folder".into()); }
        #[cfg(target_os = "macos")]
        if mac::is_package(path) { return Err("package".into()); }
        if path.file_name().is_some_and(|s| s.eq_ignore_ascii_case("node_modules"))
            || self.managed_paths.iter().any(|g| g.is_match(path))
        {
            return Err("folder handled by Poo’s cleanup rules".into());
        }
        if !readable_without_blocking(path) { return Err("folder access unavailable".into()); }
        match fs::symlink_metadata(path.join(".git")) {
            Ok(_) => return Err("git checkout".into()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(error(e)),
        }
        let names = names(path).map_err(error)?;
        if names.iter().any(|n| n.eq_ignore_ascii_case(".git")) {
            return Err("git checkout".into());
        }
        let name = path.file_name().and_then(|s| s.to_str()).ok_or("unsupported folder name")?;
        if self.artifacts.iter().any(|r| r.matches_artifact(name, path, siblings, &names)) {
            return Err("folder handled by Poo’s cleanup rules".into());
        }
        Ok(names)
    }

    fn check(&self, path: &Path) -> Result<Candidate, String> {
        let path = std::path::absolute(path).map_err(error)?;
        if path.to_str().is_none() { return Err("unsupported file name encoding".into()); }
        let rel = path.strip_prefix(&self.home).map_err(|_| "outside the personal file roots")?;
        let parts: Vec<_> = rel.components().collect();
        if parts.is_empty() || parts.iter().any(|p| !matches!(p, Component::Normal(_))) {
            return Err("expected a file path inside the personal file roots".into());
        }
        if parts.len() > 1 && !self.folders.contains(&self.home.join(parts[0])) {
            return Err("outside the personal file roots".into());
        }
        let mut parent = self.home.clone();
        let mut siblings = if parts.len() > 1 { names(&parent).map_err(error)? } else { vec![] };
        for part in &parts[..parts.len() - 1] {
            parent.push(part);
            siblings = self.folder_names(&parent, &siblings)?;
        }
        if held_back(&path) { return Err("file access unavailable".into()); }
        let candidate = Candidate::read(path, self.device)?;
        if fs::canonicalize(&candidate.path).map_err(error)? != candidate.path {
            return Err("path must resolve directly inside a personal file root".into());
        }
        Ok(candidate)
    }

    fn walk(&self, min: u64, duplicates: bool, skipped: &mut BTreeSet<PathBuf>) -> Vec<Candidate> {
        let mut found = vec![];
        let mut pending = vec![(self.home.clone(), names(&self.home), true)];
        while let Some((dir, entries, loose_only)) = pending.pop() {
            let Ok(entries) = entries else {
                skipped.insert(dir);
                continue;
            };
            for name in &entries {
                let path = dir.join(name);
                if name.starts_with('.') || package_extension(&path) { continue; }
                if held_back(&path) {
                    skipped.insert(path);
                    continue;
                }
                let md = match fs::symlink_metadata(&path) {
                    Ok(md) => md,
                    Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                        skipped.insert(path);
                        continue;
                    }
                    Err(_) => continue,
                };
                if eligible(&path, &md, self.device).is_err() { continue; }
                if md.is_file() {
                    let size = if duplicates { md.len() } else { md.blocks() * 512 };
                    if size >= min { found.push(Candidate { path, md }); }
                } else if md.is_dir() && (!loose_only || self.folders.contains(&path)) {
                    match self.folder_names(&path, &entries) {
                        Ok(children) => pending.push((path, Ok(children), false)),
                        Err(reason) if matches!(reason.as_str(), "package" | "git checkout" | "folder handled by Poo’s cleanup rules") => {}
                        Err(_) => { skipped.insert(path); }
                    }
                }
            }
        }
        found.sort_by(|a, b| a.path.cmp(&b.path));
        let mut seen = HashSet::new();
        found.retain(|f| seen.insert(f.identity()));
        found
    }
}

fn names(path: &Path) -> io::Result<Vec<String>> {
    fs::read_dir(path)?
        .filter_map(|entry| match entry {
            Ok(entry) => entry.file_name().into_string().ok().map(Ok),
            Err(e) => Some(Err(e)),
        })
        .collect()
}

struct Candidate {
    path: PathBuf,
    md: Metadata,
}

impl Candidate {
    fn read(path: PathBuf, device: u64) -> Result<Self, String> {
        let md = fs::symlink_metadata(&path).map_err(error)?;
        eligible(&path, &md, device)?;
        if !md.is_file() { return Err("not a regular file".into()); }
        Ok(Self { path, md })
    }

    fn identity(&self) -> (u64, u64) { (self.md.dev(), self.md.ino()) }

    fn unchanged(&self, md: &Metadata) -> bool {
        (md.dev(), md.ino()) == self.identity()
            && md.len() == self.md.len()
            && (md.mtime(), md.mtime_nsec()) == (self.md.mtime(), self.md.mtime_nsec())
            && (md.ctime(), md.ctime_nsec()) == (self.md.ctime(), self.md.ctime_nsec())
            && md.is_file() && flags(md) == flags(&self.md)
    }

    fn open(&self) -> Result<File, String> {
        if !self.unchanged(&fs::symlink_metadata(&self.path).map_err(error)?) {
            return Err("file changed".into());
        }
        #[cfg(target_os = "macos")]
        let no_follow = libc::O_NOFOLLOW_ANY;
        #[cfg(not(target_os = "macos"))]
        let no_follow = libc::O_NOFOLLOW;
        let f = OpenOptions::new().read(true).custom_flags(no_follow | libc::O_NONBLOCK).open(&self.path).map_err(error)?;
        if !self.unchanged(&f.metadata().map_err(error)?) { return Err("file changed".into()); }
        Ok(f)
    }

    fn digest(&self, prefix: bool) -> Result<[u8; 32], String> {
        #[cfg(target_os = "macos")]
        let _policy = mac::NoMaterialize::new().map_err(error)?;
        let mut file = self.open()?;
        let mut hash = Sha256::new();
        let mut buf = [0; CHUNK];
        if prefix {
            let size = self.md.len().min(CHUNK as u64) as usize;
            file.read_exact(&mut buf[..size]).map_err(error)?;
            hash.update(&buf[..size]);
        } else {
            io::copy(&mut file, &mut hash).map_err(error)?;
        }
        if !self.unchanged(&file.metadata().map_err(error)?) { return Err("file changed".into()); }
        Ok(hash.finalize().into())
    }

    fn private(&self) -> Option<u64> {
        #[cfg(target_os = "macos")]
        { crate::bulk::private_size(&self.path).map(|p| p.min(self.md.blocks() * 512)) }
        #[cfg(not(target_os = "macos"))]
        { None }
    }

    fn details(self, last_used: Option<i64>, added: Option<i64>, now: i64) -> PersonalFile {
        let bytes = self.md.blocks() * 512;
        let private = self.private();
        let modified = self.md.mtime();
        // The latest sign of use: Spotlight only knows about opens, so a file an app keeps
        // writing to, or one just copied here, would otherwise look old.
        let last_used = [last_used, added].into_iter().flatten().fold(modified, i64::max);
        PersonalFile {
            kind: kind(&self.path),
            path: self.path,
            bytes,
            modified,
            last_used,
            unused_days: now.saturating_sub(last_used).max(0) / 86400,
            frees: if self.md.nlink() == 1 { private.unwrap_or(0) } else { 0 },
            shares_space: private.is_some_and(|p| p < bytes),
        }
    }
}

fn kind(path: &Path) -> &'static str {
    match extension(path).as_str() {
        "mov" | "mp4" | "m4v" | "mkv" | "avi" | "webm" | "mpeg" | "mpg" => "video",
        "jpg" | "jpeg" | "png" | "gif" | "tiff" | "heic" | "webp" | "raw" | "psd" => "image",
        "mp3" | "wav" | "m4a" | "aac" | "flac" | "aiff" | "ogg" => "audio",
        "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "zst" | "xip" => "archive",
        "dmg" | "iso" | "img" | "sparseimage" => "disk_image",
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "pages" | "numbers"
        | "key" | "txt" | "rtf" | "epub" | "odt" | "csv" | "md" => "document",
        _ => "other",
    }
}

fn details(files: Vec<Candidate>, now: i64) -> Vec<PersonalFile> {
    let paths: Vec<_> = files.iter().map(|f| f.path.clone()).collect();
    let spotlight = |attr| paths.chunks(32).flat_map(|batch| crate::apps::spotlight(attr, batch)).collect::<Vec<_>>();
    let used = spotlight("kMDItemLastUsedDate");
    let added = spotlight("kMDItemDateAdded");
    files.into_iter().zip(used).zip(added).map(|((f, u), a)| f.details(u, a, now)).collect()
}

fn hash_groups(files: Vec<Candidate>, prefix: bool, skipped: &mut BTreeSet<PathBuf>) -> Vec<Vec<Candidate>> {
    let hashed: Vec<_> = files.into_par_iter().map(|f| {
        let digest = f.digest(prefix);
        (f, digest)
    }).collect();
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for (f, digest) in hashed {
        match digest {
            Ok(digest) => groups.entry(digest).or_default().push(f),
            Err(_) => { skipped.insert(f.path); }
        }
    }
    groups.into_values().filter(|g| g.len() > 1).collect()
}

pub fn list(roots: &Roots, min: u64, unused_days: Option<u64>, duplicates: bool) -> Result<Listing, String> {
    #[cfg(target_os = "macos")]
    let _policy = mac::NoMaterialize::new().map_err(error)?;
    let mut out = Listing { files: None, groups: None, skipped: BTreeSet::new(), min, unused_days, duplicates };
    let files = roots.walk(min, duplicates, &mut out.skipped);
    let now = crate::util::now();
    if duplicates {
        let mut lengths = BTreeMap::<_, Vec<_>>::new();
        for f in files { lengths.entry(f.md.len()).or_default().push(f); }
        let mut groups = vec![];
        for files in lengths.into_values().filter(|g| g.len() > 1) {
            for files in hash_groups(files, true, &mut out.skipped) {
                for files in hash_groups(files, false, &mut out.skipped) {
                    let mut files = details(files, now);
                    files.retain(|f| unused_days.map_or(true, |days| f.unused_days as u64 >= days));
                    if files.len() > 1 {
                        let bytes = files[0].bytes;
                        let frees = files.iter().skip(1).map(|f| f.frees).sum();
                        groups.push(Group { bytes, files, frees });
                    }
                }
            }
        }
        groups.sort_by_key(|g| std::cmp::Reverse((g.frees, g.bytes)));
        out.groups = Some(groups);
    } else {
        let mut files = details(files, now);
        files.retain(|f| unused_days.map_or(true, |days| f.unused_days as u64 >= days));
        files.sort_by_key(|f| std::cmp::Reverse(f.bytes));
        out.files = Some(files);
    }
    Ok(out)
}

fn compare(a: &Candidate, b: &Candidate) -> Result<(), String> {
    if a.identity() == b.identity() { return Err("same file as the copy to keep".into()); }
    if a.md.len() != b.md.len() { return Err("differs from the copy to keep".into()); }
    let (mut a_file, mut b_file) = (a.open()?, b.open()?);
    let (mut left, mut right) = ([0; CHUNK], [0; CHUNK]);
    let mut remaining = a.md.len();
    while remaining > 0 {
        let n = remaining.min(CHUNK as u64) as usize;
        a_file.read_exact(&mut left[..n]).map_err(error)?;
        b_file.read_exact(&mut right[..n]).map_err(error)?;
        if left[..n] != right[..n] { return Err("differs from the copy to keep".into()); }
        remaining -= n as u64;
    }
    if !a.unchanged(&a_file.metadata().map_err(error)?) || !b.unchanged(&b_file.metadata().map_err(error)?) {
        return Err("file changed during comparison".into());
    }
    Ok(())
}

pub fn trash(roots: &Roots, paths: &[PathBuf], keep: Option<&Path>, dry_run: bool) -> Result<TrashResult, String> {
    #[cfg(target_os = "macos")]
    let _policy = mac::NoMaterialize::new().map_err(error)?;
    let read_only = crate::clean::read_only();
    let dry_run = dry_run || read_only;
    let only_under = crate::clean::clean_only_under().transpose()?;
    let targets: Vec<_> = paths.iter().map(|path| roots.check(path)).collect();
    let mut out = TrashResult { trashed: vec![], bytes: 0, skipped: vec![], dry_run, read_only, note: TRASH_NOTE };
    let mut seen = HashSet::new();
    for (path, target) in paths.iter().zip(&targets) {
        let move_one = || -> Result<(PathBuf, u64), String> {
            let first = target.as_ref().map_err(Clone::clone)?;
            if only_under.as_ref().is_some_and(|dir| !first.path.starts_with(dir)) {
                return Err("outside POO_CLEAN_ONLY_UNDER".into());
            }
            let kept = if let Some(keep) = keep {
                let kept = roots.check(keep).map_err(|e| format!("cannot keep {}: {}", keep.display(), e))?;
                if targets.iter().filter_map(|t| t.as_ref().ok()).any(|t| t.identity() == kept.identity()) {
                    return Err("the copy to keep is among the trash paths (possibly a hard link)".into());
                }
                compare(first, &kept)?;
                Some(kept)
            } else {
                None
            };
            let current = roots.check(path)?;
            if !first.unchanged(&current.md) { return Err("file changed".into()); }
            let bytes = if current.md.nlink() == 1 { current.private().unwrap_or(0) } else { 0 };
            if let Some(kept) = kept {
                let current_keep = roots.check(&kept.path)?;
                if !kept.unchanged(&current_keep.md) { return Err("copy to keep changed".into()); }
            }
            if !current.unchanged(&fs::symlink_metadata(&current.path).map_err(error)?) {
                return Err("file changed".into());
            }
            if !dry_run { crate::clean::trash_path(&current.path)?; }
            Ok((current.path, bytes))
        };
        let result = if !seen.insert(path) { Err("path given more than once".into()) } else { move_one() };
        match result {
            Ok((path, bytes)) => {
                out.trashed.push(path);
                out.bytes += bytes;
            }
            Err(error) => out.skipped.push(Skipped { path: path.display().to_string(), error }),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Sandbox(PathBuf);
    impl Sandbox {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!(
                "poo-files-{}-{}-{}", std::process::id(), crate::util::now(), NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&dir).unwrap();
            let dir = dir.canonicalize().unwrap();
            fs::create_dir(dir.join("Documents")).unwrap();
            Self(dir)
        }

        fn put(&self, path: &str, data: &[u8]) -> PathBuf {
            let path = self.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, data).unwrap();
            path
        }

        fn roots(&self) -> Roots {
            Roots::new(&self.0, &crate::catalog::load(&crate::config::Config::default())).unwrap()
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) { fs::remove_dir_all(&self.0).unwrap(); }
    }

    #[test]
    fn files_excludes_packages_git_hidden_symlinks_and_managed_folders() {
        let home = Sandbox::new();
        let data = vec![42; 32 * 1024];
        let allowed = home.put("Documents/family/video.mp4", &data);
        let loose = home.put("loose.txt", &data);
        home.put("Documents/Album.photoslibrary/video.mp4", &data);
        home.put("Documents/checkout/.git", b"gitdir: else");
        home.put("Documents/checkout/video.mp4", &data);
        home.put("Documents/.secret/video.mp4", &data);
        home.put("Documents/.secret.mp4", &data);
        home.put("Documents/project/node_modules/video.mp4", &data);
        home.put("Library/video.mp4", &data);
        home.put("Other/video.mp4", &data);
        home.put("Documents/empty", b"");
        symlink(&allowed, home.0.join("Documents/link")).unwrap();
        symlink(home.0.join("Other"), home.0.join("Documents/folder-link")).unwrap();
        let roots = home.roots();
        let result = list(&roots, 1, None, false).unwrap();
        assert_eq!(result.files.unwrap().iter().map(|f| &f.path).collect::<Vec<_>>(), vec![&allowed, &loose]);
        assert!(list(&roots, 100_000_000, None, false).unwrap().files.unwrap().is_empty());
        for path in ["Documents/Album.photoslibrary/video.mp4", "Documents/checkout/video.mp4",
            "Documents/.secret.mp4", "Documents/project/node_modules/video.mp4", "Documents/folder-link/video.mp4"]
        {
            assert!(roots.check(&home.0.join(path)).is_err(), "{path}");
        }
    }

    #[test]
    fn files_duplicates_check_the_whole_file_and_count_inodes_once() {
        let home = Sandbox::new();
        let mut data = vec![42; CHUNK + 1];
        let a = home.put("Documents/a", &data);
        let b = home.put("Documents/b", &data);
        fs::hard_link(&a, home.0.join("Documents/hard-link")).unwrap();
        data[CHUNK] = 43;
        home.put("Documents/same-prefix", &data);
        data[0] = 44;
        home.put("Documents/same-length", &data);
        let roots = home.roots();
        let groups = list(&roots, CHUNK as u64, None, true).unwrap().groups.unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].files.iter().map(|f| &f.path).collect::<Vec<_>>(), vec![&a, &b]);
        assert_eq!(groups[0].files[0].frees, 0);
        assert!(list(&roots, CHUNK as u64 + 2, None, true).unwrap().groups.unwrap().is_empty());
    }

    #[test]
    fn files_trash_checks_roots_and_the_kept_copy() {
        let home = Sandbox::new();
        let outside = Sandbox::new();
        let a = home.put("Documents/a", b"abc");
        let b = home.put("Documents/b", b"abc");
        let link = home.0.join("Documents/link");
        let hard = home.0.join("Documents/hard");
        fs::hard_link(&a, &hard).unwrap();
        symlink(&a, &link).unwrap();
        let roots = home.roots();
        let preview = |paths: &[PathBuf], keep| trash(&roots, paths, keep, true).unwrap();
        let refused = [outside.put("elsewhere", b"abc"), link, home.0.join("Documents")];
        assert_eq!(preview(&refused, None).skipped.len(), 3);
        assert_eq!(preview(std::slice::from_ref(&a), Some(&b)).trashed, vec![a.clone()]);
        assert!(preview(std::slice::from_ref(&a), Some(&hard)).trashed.is_empty());
        assert!(preview(&[a.clone(), b.clone()], Some(&b)).trashed.is_empty());
        fs::write(&b, b"xyz").unwrap();
        let changed = preview(std::slice::from_ref(&a), Some(&b));
        assert!(changed.skipped[0].error.contains("differs"));
        let missing = home.0.join("Documents/missing");
        assert!(preview(&[a], Some(&missing)).skipped[0].error.contains("cannot keep"));
    }

    #[test]
    fn files_count_from_the_latest_sign_of_use() {
        let home = Sandbox::new();
        let path = home.put("Documents/a", b"abc");
        let day = 86400;
        let modified = fs::metadata(&path).unwrap().mtime();
        let read = || Candidate::read(path.clone(), home.roots().device).unwrap();
        let days = |used, added| read().details(used, added, modified + 10 * day).unused_days;
        assert_eq!(days(None, None), 10);
        assert_eq!(days(Some(modified - 700 * day), None), 10);
        assert_eq!(days(Some(modified - 700 * day), Some(modified + 4 * day)), 6);
        assert_eq!(days(Some(modified + 9 * day), None), 1);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn files_apfs_clones_only_count_private_blocks() {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        let home = Sandbox::new();
        let a = home.put("Documents/a", &vec![42; CHUNK * 2]);
        let b = home.0.join("Documents/b");
        let src = CString::new(a.as_os_str().as_bytes()).unwrap();
        let dst = CString::new(b.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::clonefile(src.as_ptr(), dst.as_ptr(), 0) }, 0, "{}", io::Error::last_os_error());
        let groups = list(&home.roots(), 1, None, true).unwrap().groups.unwrap();
        assert_eq!(groups.len(), 1);
        assert!(groups[0].files.iter().all(|f| f.shares_space && f.bytes > 0));
        assert_eq!(groups[0].frees, 0);
    }
}
