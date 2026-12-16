//! Startup items (launchd agents and daemons) whose program is gone, usually left behind by an
//! uninstalled app. Only reported. Login items kept by macOS itself need root to read, so they
//! are not covered.

use crate::util::{home, system_time_secs};
use plist::Value;
use serde::Serialize;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Serialize)]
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
}

#[derive(Default, Serialize)]
pub struct Report {
    pub items: Vec<Item>,
    pub unreadable: usize,
}

pub fn list() -> Report {
    scan(
        &[
            (home().join("Library/LaunchAgents"), Scope::User),
            ("/Library/LaunchAgents".into(), Scope::AllUsers),
            ("/Library/LaunchDaemons".into(), Scope::System),
        ],
        Path::new("/Volumes"),
    )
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
            let dict = match Value::from_file(&path) {
                Ok(Value::Dictionary(dict)) => dict,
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
            let Some(program) = missing_program(&dict, volumes) else { continue };
            let name = Path::new(program).iter().filter_map(|part| part.to_str())
                .find_map(|part| part.strip_suffix(".app")).unwrap_or(label);
            let enabled = |key| dict.get(key).and_then(Value::as_boolean) == Some(true);
            let modified = entry.metadata().ok().and_then(|md| md.modified().ok())
                .map(system_time_secs).unwrap_or_default();
            report.items.push(Item {
                label: label.into(),
                name: name.into(),
                plist: path,
                program: program.into(),
                scope: *scope,
                run_at_load: enabled("RunAtLoad") || enabled("KeepAlive"),
                modified,
            });
        }
    }
    report.items.sort_by(|a, b| a.plist.cmp(&b.plist));
    report
}

fn missing_program<'a>(dict: &'a plist::Dictionary, volumes: &Path) -> Option<&'a str> {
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
            let script = args?.get(1)?.as_string()?;
            fs::metadata(program_path(script, volumes)?)
                .is_err_and(|e| e.kind() == ErrorKind::NotFound).then_some(script)
        }
        Err(e) if e.kind() == ErrorKind::NotFound => Some(program),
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

#[cfg(test)]
mod tests {
    use super::*;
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
}
