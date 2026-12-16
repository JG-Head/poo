//! Startup items (launchd agents and daemons) whose program is gone, usually left behind by an
//! uninstalled app. Login items kept by macOS itself need root to read, so they
//! are not covered.

use crate::util::{home, system_time_secs};
use plist::Value;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::ErrorKind;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    User,
    AllUsers,
    System,
}

impl Scope {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::User => "user",
            Self::AllUsers => "all_users",
            Self::System => "system",
        }
    }
}

#[derive(Serialize)]
pub struct Item {
    pub label: String,
    pub name: String,
    pub plist: PathBuf,
    pub program: String,
    pub scope: Scope,
    pub run_at_load: bool,
    pub modified: i64,
    #[serde(skip)]
    metadata: fs::Metadata,
}

#[derive(Default, Serialize)]
pub struct Report {
    pub items: Vec<Item>,
    pub unreadable: usize,
    #[serde(skip)]
    with_program: HashSet<OsString>,
}

pub fn list() -> Report {
    scan(&folders(), Path::new("/Volumes"))
}

fn folders() -> [(PathBuf, Scope); 3] {
    [
        (home().join("Library/LaunchAgents"), Scope::User),
        ("/Library/LaunchAgents".into(), Scope::AllUsers),
        ("/Library/LaunchDaemons".into(), Scope::System),
    ]
}

fn scan(folders: &[(PathBuf, Scope)], volumes: &Path) -> Report {
    let mut report = Report::default();
    for (folder, scope) in folders {
        let Ok(entries) = fs::read_dir(folder) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|ext| ext != "plist")
                || !entry.file_type().is_ok_and(|ty| ty.is_file())
            {
                continue;
            }
            let (dict, metadata) = match open_plist(&path).and_then(|file| {
                let metadata = file.metadata()?;
                let value = Value::from_reader(file).map_err(std::io::Error::other)?;
                Ok((value, metadata))
            }) {
                Ok((Value::Dictionary(dict), metadata)) => (dict, metadata),
                Ok(_) => continue,
                Err(_) => {
                    report.unreadable += 1;
                    continue;
                }
            };
            let label = dict.get("Label").and_then(Value::as_string)
                .unwrap_or_else(|| path.file_stem().and_then(|s| s.to_str()).unwrap_or_default());
            if label.starts_with("com.apple.") {
                continue;
            }
            let program = match program_status(&dict, volumes) {
                Some(Program::Missing(program)) => program,
                Some(Program::Exists) => {
                    report.with_program.insert(path.into_os_string());
                    continue;
                }
                None => continue,
            };
            let name = Path::new(program).iter().filter_map(|part| part.to_str())
                .find_map(|part| part.strip_suffix(".app")).unwrap_or(label);
            let enabled = |key| dict.get(key).and_then(Value::as_boolean) == Some(true);
            let modified = metadata.modified().ok().map(system_time_secs).unwrap_or_default();
            report.items.push(Item {
                label: label.into(),
                name: name.into(),
                plist: path,
                program: program.into(),
                scope: *scope,
                run_at_load: enabled("RunAtLoad") || enabled("KeepAlive"),
                modified,
                metadata,
            });
        }
    }
    report.items.sort_by(|a, b| a.plist.cmp(&b.plist));
    report
}

enum Program<'a> {
    Missing(&'a str),
    Exists,
}

fn program_status<'a>(dict: &'a plist::Dictionary, volumes: &Path) -> Option<Program<'a>> {
    if dict.contains_key("BundleProgram") {
        return None;
    }
    let args = dict.get("ProgramArguments").and_then(Value::as_array);
    let program = match dict.get("Program") {
        Some(program) => program.as_string()?,
        None => args?.first()?.as_string()?,
    };
    let path = program_path(program, volumes)?;
    let interpreter = matches!(path.file_name().and_then(|name| name.to_str()),
        Some("sh" | "bash" | "zsh" | "python3" | "perl" | "ruby" | "node"));
    match fs::metadata(path) {
        Ok(_) if interpreter => {
            let script = args.and_then(|args| args.get(1)).and_then(Value::as_string)
                .and_then(|script| program_path(script, volumes).map(|path| (script, path)));
            let Some((script, script_path)) = script else { return Some(Program::Exists) };
            match fs::metadata(script_path) {
                Ok(_) => Some(Program::Exists),
                Err(e) if e.kind() == ErrorKind::NotFound => Some(Program::Missing(script)),
                _ => None,
            }
        }
        Ok(_) => Some(Program::Exists),
        Err(e) if e.kind() == ErrorKind::NotFound => Some(Program::Missing(program)),
        _ => None,
    }
}

fn program_path<'a>(program: &'a str, volumes: &Path) -> Option<&'a Path> {
    let path = Path::new(program);
    if !path.is_absolute() || program.contains(['~', '$']) {
        return None;
    }
    if let Some(volume) = path.strip_prefix(volumes).ok().and_then(|p| p.iter().next()) {
        // A directory left behind at a mount point can exist on the boot filesystem.
        let root = fs::metadata(volumes).ok()?;
        let mount = fs::symlink_metadata(volumes.join(volume)).ok()?;
        if !mount.is_dir() || mount.dev() == root.dev() {
            return None;
        }
    }
    Some(path)
}

#[derive(Serialize)]
pub struct Skipped {
    pub path: String,
    pub error: String,
}

#[derive(Serialize)]
pub struct Removal {
    pub trashed: Vec<PathBuf>,
    pub skipped: Vec<Skipped>,
    pub dry_run: bool,
    pub read_only: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub needs_admin: Option<Vec<PathBuf>>,
}

impl Removal {
    fn skip(&mut self, path: &Path, error: impl Into<String>) {
        self.skipped.push(Skipped { path: path.display().to_string(), error: error.into() });
    }
}

pub fn remove(paths: &[PathBuf], dry_run: bool, admin: bool, prompt: Option<&str>) -> Removal {
    let trash = (unsafe { libc::geteuid() } != 0).then(|| home().join(".Trash"));
    remove_from(
        paths, dry_run, admin, prompt, &folders(), Path::new("/Volumes"),
        trash.as_deref(), crate::clean::trash_path,
        run_admin, |args| run_command("/bin/launchctl", args),
    )
}

fn remove_from(
    paths: &[PathBuf], dry_run: bool, admin: bool, prompt: Option<&str>,
    folders: &[(PathBuf, Scope)], volumes: &Path, trash: Option<&Path>,
    trash_path: impl Fn(&Path) -> Result<(), String>,
    osascript: impl Fn(&[&OsStr]) -> Result<Vec<u8>, String>,
    launchctl: impl Fn(&[&str]) -> Result<Vec<u8>, String>,
) -> Removal {
    let read_only = crate::clean::read_only();
    let dry_run = dry_run || read_only;
    let mut out = Removal {
        trashed: vec![], skipped: vec![], dry_run, read_only,
        needs_admin: dry_run.then(Vec::new),
    };
    let report = scan(folders, volumes);
    let mut items = HashMap::new();
    for item in &report.items {
        // HOME=/ can make the user folder overlap a system folder.
        let entry = items.entry(item.plist.as_os_str()).or_insert(item);
        if item.scope != Scope::User { *entry = item; }
    }
    let mut seen = HashSet::new();
    let mut copies = Vec::new();
    for path in paths {
        if !seen.insert(path.as_os_str()) { continue; }
        let Some(&item) = items.get(path.as_os_str()) else {
            let reason = if report.with_program.contains(path.as_os_str()) {
                "its program exists"
            } else {
                "not a startup item"
            };
            out.skip(path, reason);
            continue;
        };
        if path.to_str().is_none() {
            out.skip(path, "startup plist path is not valid UTF-8");
            continue;
        }
        if let Err(error) = check_plist(item) {
            out.skip(path, error);
            continue;
        }
        if item.scope != Scope::User {
            if let Some(needs_admin) = &mut out.needs_admin { needs_admin.push(path.clone()); }
            if !admin {
                out.skip(path, "needs an administrator (pass --admin)");
                continue;
            }
        }
        if dry_run {
            out.trashed.push(path.clone());
        } else if item.scope == Scope::User {
            match trash_path(path) {
                Ok(()) => {
                    out.trashed.push(path.clone());
                    unload_agent(item, &launchctl);
                }
                Err(error) => out.skip(path, error),
            }
        } else if let Some(trash) = trash {
            match copy_to_trash(item, trash) {
                Ok(copy) => copies.push((item, copy)),
                Err(error) => out.skip(path, format!("could not copy to Trash: {}", error)),
            }
        } else {
            out.skip(path, "run Poo as your own user to copy to your Trash");
        }
    }
    copies.retain(|(item, copy)| match check_plist(item) {
        Ok(()) => true,
        Err(error) => {
            out.skip(&item.plist, copy.discard(error));
            false
        }
    });
    if !copies.is_empty() {
        let prompt = prompt.unwrap_or("Poo wants to remove startup items for all users whose program is gone.");
        let mut args = vec![OsStr::new("-e"), OsStr::new(ADMIN_SCRIPT), OsStr::new("--"), OsStr::new(prompt)];
        for (item, _) in &copies {
            let label = if item.scope == Scope::System && safe_label(&item.label) { &item.label } else { "" };
            args.extend([item.plist.as_os_str(), OsStr::new(label)]);
        }
        let error = osascript(&args).err().map(|error| {
            if error.trim_end().ends_with("(-128)") { "cancelled".into() } else { error }
        });
        for (item, copy) in copies {
            match fs::symlink_metadata(&item.plist) {
                Err(e) if e.kind() == ErrorKind::NotFound => {
                    out.trashed.push(item.plist.clone());
                    if item.scope == Scope::AllUsers { unload_agent(item, &launchctl); }
                }
                Ok(_) => {
                    let reason = error.clone().unwrap_or_else(|| "startup plist was not removed".into());
                    out.skip(&item.plist, copy.discard(reason));
                }
                Err(e) => out.skip(&item.plist, format!("could not verify removal: {}", e)),
            }
        }
    }
    out
}

fn open_plist(path: &Path) -> std::io::Result<fs::File> {
    let file = fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path)?;
    if !file.metadata()?.is_file() {
        return Err(std::io::Error::other("startup plist is not a regular file"));
    }
    Ok(file)
}

fn check_metadata(first: &fs::Metadata, current: &fs::Metadata) -> Result<(), String> {
    let identity = |md: &fs::Metadata| (md.dev(), md.ino(), md.mtime(), md.mtime_nsec(), md.ctime(), md.ctime_nsec());
    if !current.is_file() || identity(first) != identity(current) {
        return Err("startup plist changed after the scan".into());
    }
    Ok(())
}

fn check_plist(item: &Item) -> Result<(), String> {
    let current = fs::symlink_metadata(&item.plist).map_err(|e| e.to_string())?;
    check_metadata(&item.metadata, &current)
}

struct TrashCopy {
    path: PathBuf,
    file: fs::File,
}

impl TrashCopy {
    fn discard(&self, reason: String) -> String {
        let discard = || {
            let current = fs::symlink_metadata(&self.path)?;
            let copy = self.file.metadata()?;
            if (current.dev(), current.ino()) == (copy.dev(), copy.ino()) {
                fs::remove_file(&self.path)?;
            }
            Ok::<_, std::io::Error>(())
        };
        match discard() {
            Ok(()) => reason,
            Err(e) if e.kind() == ErrorKind::NotFound => reason,
            Err(e) => format!("{} (could not discard Trash copy: {})", reason, e),
        }
    }
}

fn copy_to_trash(item: &Item, trash: &Path) -> Result<TrashCopy, String> {
    let mut source = open_plist(&item.plist).map_err(|e| e.to_string())?;
    check_metadata(&item.metadata, &source.metadata().map_err(|e| e.to_string())?)?;
    fs::create_dir_all(trash).map_err(|e| e.to_string())?;
    for target in crate::clean::trash_targets(&item.plist, trash) {
        match fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&target) {
            Ok(file) => {
                let mut copy = TrashCopy { path: target, file };
                if let Err(e) = std::io::copy(&mut source, &mut copy.file).and_then(|_| copy.file.sync_all()) {
                    return Err(copy.discard(e.to_string()));
                }
                return Ok(copy);
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    unreachable!()
}

fn safe_label(label: &str) -> bool {
    !label.is_empty() && label.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

fn unload_agent(item: &Item, launchctl: &impl Fn(&[&str]) -> Result<Vec<u8>, String>) {
    if !safe_label(&item.label) || item.plist.as_os_str().as_bytes().contains(&b'\n') { return; }
    let service = format!("gui/{}/{}", unsafe { libc::getuid() }, item.label);
    let Ok(data) = launchctl(&["print", &service]) else { return };
    let lines = data.split(|&b| b == b'\n');
    let mut fields = lines.clone().skip_while(|line| !line.starts_with(b"\tpath = "));
    let path = fields.next().and_then(|line| line.strip_prefix(b"\tpath = "));
    let agent_type = b"\ttype = LaunchAgent".as_slice();
    // A newline in a different plist's path must not impersonate a complete path field.
    if path == Some(item.plist.as_os_str().as_bytes()) && fields.next() == Some(agent_type)
        && lines.filter(|line| line.starts_with(b"\ttype = ")).count() == 1
    {
        let _ = launchctl(&["bootout", &service]);
    }
}

const ADMIN_SCRIPT: &str = r#"on run argv
    set commandText to "failed=0;"
    repeat with i from 2 to (count argv) by 2
        set plistPath to item i of argv
        set serviceLabel to item (i + 1) of argv
        set commandText to commandText & " if /bin/rm -f -- " & quoted form of plistPath & "; then"
        if serviceLabel is "" then
            set commandText to commandText & " :;"
        else
            set commandText to commandText & " /bin/launchctl bootout " & quoted form of ("system/" & serviceLabel) & " || :;"
        end if
        set commandText to commandText & " else failed=1; fi;"
    end repeat
    do shell script (commandText & " exit $failed") with prompt (item 1 of argv) with administrator privileges
end run"#;

fn run_admin(args: &[&OsStr]) -> Result<Vec<u8>, String> {
    for pair in args[4..].chunks_exact(2) {
        let path = Path::new(pair[0]);
        let folder = path.parent().ok_or("missing startup folder")?;
        if folder != Path::new("/Library/LaunchAgents") && folder != Path::new("/Library/LaunchDaemons") {
            return Err("outside the system startup folders".into());
        }
        // The entire path to the folder must stay outside the invoking user's control.
        for dir in folder.ancestors() {
            let md = fs::symlink_metadata(dir).map_err(|e| e.to_string())?;
            let dir_c = std::ffi::CString::new(dir.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
            if !md.is_dir() || md.uid() != 0 || md.mode() & 0o022 != 0
                || unsafe { libc::access(dir_c.as_ptr(), libc::W_OK) } == 0
            {
                return Err(format!("untrusted startup folder: {}", dir.display()));
            }
        }
        if !fs::symlink_metadata(path).is_ok_and(|md| md.is_file()) {
            return Err(format!("startup plist is no longer a regular file: {}", path.display()));
        }
    }
    run_command("/usr/bin/osascript", args)
}

fn run_command(command: &str, args: &[impl AsRef<OsStr>]) -> Result<Vec<u8>, String> {
    let output = Command::new(command).args(args).current_dir("/").output().map_err(|e| e.to_string())?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        let error = String::from_utf8_lossy(&output.stderr);
        let error = error.trim();
        Err(if error.is_empty() { format!("{}: {}", command, output.status) } else { error.into() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::os::unix::fs::symlink;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let root = std::env::temp_dir().join(format!(
                "poo-startup-{}-{}-{}", std::process::id(), crate::util::now(),
                NEXT.fetch_add(1, Ordering::Relaxed),
            ));
            fs::create_dir_all(root.join("LaunchAgents")).unwrap();
            fs::create_dir_all(root.join("Volumes/Disconnected")).unwrap();
            Self(root)
        }

        fn write(&self, stem: &str, dict: &str) {
            fs::write(self.0.join(format!("LaunchAgents/{stem}.plist")),
                format!(r#"<?xml version="1.0"?><plist version="1.0"><dict>{dict}</dict></plist>"#)).unwrap();
        }

        fn program(&self, stem: &str, path: &Path) {
            self.write(stem, &format!("<key>Program</key><string>{}</string>", path.display()));
        }

        fn report(&self) -> Report {
            scan(&[(self.0.join("LaunchAgents"), Scope::User)], &self.0.join("Volumes"))
        }

        fn path(&self, stem: &str) -> PathBuf {
            self.0.join("LaunchAgents").join(format!("{stem}.plist"))
        }

        fn orphan(&self, stem: &str) -> PathBuf {
            self.program(stem, &self.0.join("missing"));
            self.path(stem)
        }

        fn remove(
            &self, paths: &[PathBuf], scope: Scope, dry_run: bool, admin: bool,
            osascript: impl Fn(&[&OsStr]) -> Result<Vec<u8>, String>,
            launchctl: impl Fn(&[&str]) -> Result<Vec<u8>, String>,
        ) -> Removal {
            remove_from(
                paths, dry_run, admin, Some("Poo's prompt with a $ and \"quotes\""),
                &[(self.0.join("LaunchAgents"), scope)], &self.0.join("Volumes"), Some(&self.0.join(".Trash")),
                |path| {
                    let trash = self.0.join(".Trash");
                    fs::create_dir_all(&trash).unwrap();
                    fs::rename(path, trash.join(path.file_name().unwrap())).map_err(|e| e.to_string())
                },
                osascript, launchctl,
            )
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn reports_missing_program_and_dangling_symlink() {
        let f = Fixture::new();
        let missing = f.0.join("Missing.app/Contents/MacOS/program");
        let dangling = f.0.join("dangling");
        symlink(&missing, &dangling).unwrap();
        f.program("dangling", &dangling);
        f.write("missing", &format!("<key>Label</key><string>example</string>\
            <key>Program</key><string>{}</string><key>KeepAlive</key><true/>", missing.display()));
        let report = f.report();
        assert_eq!(report.items.len(), 2);
        assert_eq!(report.items[0].label, "dangling");
        assert_eq!(report.items[0].program, dangling.to_str().unwrap());
        assert_eq!(report.items[1].label, "example");
        assert_eq!(report.items[1].name, "Missing");
        assert!(report.items[1].run_at_load);
        assert!(report.items[1].modified > 0);
    }

    #[test]
    fn ignores_existing_ambiguous_and_apple_programs() {
        let f = Fixture::new();
        f.program("existing", Path::new("/bin/ls"));
        f.write("empty", "");
        f.program("relative", Path::new("program"));
        f.program("disconnected", &f.0.join("Volumes/Disconnected/program"));
        f.program("com.apple.example", &f.0.join("missing"));
        f.program("variable", &f.0.join("$HOME/program"));
        f.program("tilde", &f.0.join("~/program"));
        f.write("bundle", "<key>BundleProgram</key><string>helper</string>\
            <key>Program</key><string>/missing</string>");
        let report = f.report();
        assert!(report.items.is_empty());
        assert_eq!(report.unreadable, 0);
    }

    #[test]
    fn checks_interpreter_script_but_ignores_flags_and_env() {
        let f = Fixture::new();
        let script = f.0.join("missing.sh");
        let make = |stem, program, flags| f.write(stem, &format!(
            "<key>ProgramArguments</key><array><string>{program}</string>{flags}<string>{}</string></array>", script.display()
        ));
        make("script", "/bin/sh", "");
        make("flag", "/bin/bash", "<string>-c</string>");
        make("env", "/usr/bin/env", "");
        let report = f.report();
        assert_eq!(report.items.len(), 1);
        assert_eq!(report.items[0].label, "script");
        assert_eq!(report.items[0].program, script.to_str().unwrap());
    }

    #[test]
    fn counts_garbage_and_skips_nonregular_plists() {
        let f = Fixture::new();
        let folder = f.0.join("LaunchAgents");
        fs::write(folder.join("garbage.plist"), "garbage").unwrap();
        symlink(folder.join("garbage.plist"), folder.join("link.plist")).unwrap();
        fs::create_dir(folder.join("folder.plist")).unwrap();
        let report = f.report();
        assert!(report.items.is_empty());
        assert_eq!(report.unreadable, 1);
    }

    #[test]
    fn removes_user_item_once_and_unloads_after_trashing() {
        let f = Fixture::new();
        let path = f.orphan("old");
        let calls = RefCell::new(Vec::new());
        let result = f.remove(&[path.clone(), path.clone()], Scope::User, false, false,
            |_| panic!("unexpected osascript"),
            |args| {
                assert!(!path.exists());
                assert!(f.0.join(".Trash/old.plist").is_file());
                assert_eq!(args[1], format!("gui/{}/old", unsafe { libc::getuid() }));
                calls.borrow_mut().push(args[0].to_owned());
                if args[0] == "print" {
                    Ok(format!("job = {{\n\tpath = {}\n\ttype = LaunchAgent\n}}\n", path.display()).into_bytes())
                } else {
                    Err("bootout failed".into())
                }
            },
        );
        assert_eq!(result.trashed, vec![path]);
        assert!(result.skipped.is_empty());
        assert_eq!(*calls.borrow(), ["print", "bootout"]);
    }

    #[test]
    fn refuses_healthy_outside_symlinked_and_inexact_paths() {
        let f = Fixture::new();
        let orphan = f.orphan("old");
        let alias = f.0.join("LaunchAgents/./old.plist");
        let outside = f.0.join("outside.plist");
        fs::copy(&orphan, &outside).unwrap();
        let link = f.path("link");
        symlink(&orphan, &link).unwrap();
        let healthy = f.path("healthy");
        f.program("healthy", Path::new("/bin/ls"));
        let result = f.remove(&[healthy, outside, link, alias], Scope::User, false, false,
            |_| panic!("unexpected osascript"), |_| panic!("unexpected launchctl"));
        assert!(result.trashed.is_empty());
        assert_eq!(result.skipped.iter().map(|s| s.error.as_str()).collect::<Vec<_>>(),
            ["its program exists", "not a startup item", "not a startup item", "not a startup item"]);
        assert!(orphan.is_file());
        assert!(!f.0.join(".Trash").exists());
    }

    #[test]
    fn all_users_needs_admin_and_dry_run_changes_nothing() {
        let f = Fixture::new();
        let path = f.orphan("old");
        let run = |dry_run, admin| f.remove(std::slice::from_ref(&path), Scope::AllUsers, dry_run, admin,
            |_| panic!("unexpected osascript"), |_| panic!("unexpected launchctl"));
        let result = run(false, false);
        assert!(result.trashed.is_empty());
        assert!(result.skipped[0].error.contains("needs an administrator"));
        let preview = run(true, false);
        assert_eq!(preview.needs_admin.as_deref(), Some(std::slice::from_ref(&path)));
        assert!(preview.trashed.is_empty());
        let preview = run(true, true);
        assert_eq!(preview.trashed, vec![path.clone()]);
        assert_eq!(preview.needs_admin, Some(vec![path.clone()]));
        assert!(path.is_file());
        assert!(!f.0.join(".Trash").exists());
    }

    #[test]
    fn admin_batches_argv_keeps_trash_copies_and_filters_labels() {
        let f = Fixture::new();
        let special = f.orphan("old 'name' \"with\" $cash");
        let normal = f.orphan("another-old");
        let trash = f.0.join(".Trash");
        fs::create_dir(&trash).unwrap();
        let filename = special.file_name().unwrap().to_string_lossy().into_owned();
        let copy = trash.join(format!("{filename} 1"));
        fs::write(trash.join(&filename), "previous copy").unwrap();
        let contents = fs::read(&special).unwrap();
        let result = f.remove(&[special.clone(), normal.clone()], Scope::System, false, true,
            |args| {
                assert_eq!(args, [
                    OsStr::new("-e"), OsStr::new(ADMIN_SCRIPT), OsStr::new("--"),
                    OsStr::new("Poo's prompt with a $ and \"quotes\""),
                    special.as_os_str(), OsStr::new(""),
                    normal.as_os_str(), OsStr::new("another-old"),
                ]);
                assert_eq!(fs::read(&copy).unwrap(), contents);
                fs::remove_file(&special).unwrap();
                fs::remove_file(&normal).unwrap();
                Ok(vec![])
            },
            |_| panic!("unexpected unprivileged launchctl"),
        );
        assert_eq!(result.trashed, vec![special, normal]);
        assert!(result.skipped.is_empty());
        assert_eq!(fs::read_to_string(trash.join(filename)).unwrap(), "previous copy");
        assert_eq!(fs::read(&copy).unwrap(), contents);
    }

    #[test]
    fn admin_cancel_discards_copy_and_leaves_plist() {
        let f = Fixture::new();
        let path = f.orphan("old");
        let result = f.remove(std::slice::from_ref(&path), Scope::AllUsers, false, true,
            |_| {
                assert!(f.0.join(".Trash/old.plist").is_file());
                Err("execution error: User canceled. (-128)".into())
            },
            |_| panic!("unexpected launchctl"),
        );
        assert!(result.trashed.is_empty());
        assert_eq!(result.skipped[0].error, "cancelled");
        assert!(path.is_file());
        assert_eq!(fs::read_dir(f.0.join(".Trash")).unwrap().count(), 0);
    }

    #[test]
    fn admin_partial_failure_leaves_only_successful_copy_and_checks_agent_path() {
        let f = Fixture::new();
        let removed = f.orphan("removed");
        let kept = f.orphan("kept");
        let result = f.remove(&[removed.clone(), kept.clone()], Scope::AllUsers, false, true,
            |_| {
                fs::remove_file(&removed).unwrap();
                Err("permission denied".into())
            },
            |args| {
                assert_eq!(args[0], "print");
                assert_eq!(args[1], format!("gui/{}/removed", unsafe { libc::getuid() }));
                assert!(!removed.exists());
                Ok(b"job = {\n\tpath = /other/removed.plist\n\ttype = LaunchAgent\n}\n".to_vec())
            },
        );
        assert_eq!(result.trashed, vec![removed]);
        assert_eq!(result.skipped[0].error, "permission denied");
        assert!(kept.is_file());
        assert!(f.0.join(".Trash/removed.plist").is_file());
        assert!(!f.0.join(".Trash/kept.plist").exists());
    }
}
