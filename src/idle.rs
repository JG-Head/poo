//! Processes worth closing: build daemons left idle, dev servers nobody looked at for hours and
//! loops that keep a whole CPU core busy. Read-only, except `quit`, which asks one process the
//! user owns to stop (SIGTERM), after checking it is still the same process.

use crate::procs;
use crate::util::tilde;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A build daemon (Gradle, Kotlin, Bazel...) doing nothing.
    Daemon,
    /// A local dev server (vite, Next.js, Jupyter...) idle for hours.
    Server,
    /// A process keeping a full core busy for a long time.
    Runaway,
}

#[derive(Debug, Clone, Serialize)]
pub struct Suggestion {
    pub pid: i32,
    /// Start time (unix seconds): `quit` checks it so a reused pid is never stopped.
    pub started: u64,
    pub name: String,
    /// What it runs (`node .../vite.js` is vite).
    pub tool: String,
    /// A name for people: "Gradle", "Next.js", or the process name.
    pub label: String,
    pub kind: Kind,
    /// The outermost app bundle it belongs to: quit the app, not one of its helpers.
    pub app: Option<String>,
    /// The folder it works in, unless that is `/`.
    pub cwd: Option<String>,
    pub age_secs: u64,
    /// Share of one core, now and on average since it started.
    pub cpu: f64,
    pub cpu_avg: f64,
    pub memory: u64,
}

/// What `classify` needs to know about a process.
#[derive(Debug, Clone, Default)]
pub struct Info {
    pub name: String,
    pub tool: String,
    pub args: Vec<String>,
    pub exe: PathBuf,
    pub age_secs: u64,
    pub cpu: f64,
    pub cpu_avg: f64,
    pub memory: u64,
}

/// Build daemons: (tool, a word one of its arguments contains, display name). They keep
/// gigabytes warm between builds and stop on their own only after hours.
const DAEMONS: &[(&str, &str, &str)] = &[
    ("gradle", "GradleDaemon", "Gradle"),
    ("java", "KotlinCompileDaemon", "Kotlin"),
    ("bazel", "", "Bazel"),
    ("java", "com.google.devtools.build.lib.bazel", "Bazel"),
    ("mvnd", "", "Maven"),
    ("java", "org.mvndaemon", "Maven"),
    ("sccache", "", "sccache"),
    ("buck2d", "", "Buck2"),
    ("nx", "daemon", "Nx"),
    ("turbo", "daemon", "Turborepo"),
];

/// Dev servers: (tool, a word one of its arguments must be, or "" for any, display name).
const SERVERS: &[(&str, &str, &str)] = &[
    ("vite", "", "Vite"),
    ("next", "dev", "Next.js"),
    ("next", "start", "Next.js"),
    ("next-server", "", "Next.js"),
    ("nuxt", "dev", "Nuxt"),
    ("nuxi", "dev", "Nuxt"),
    ("astro", "dev", "Astro"),
    ("remix", "dev", "Remix"),
    ("react-scripts", "start", "Create React App"),
    ("webpack", "serve", "webpack"),
    ("webpack-dev-server", "", "webpack"),
    ("parcel", "", "Parcel"),
    ("storybook", "dev", "Storybook"),
    ("docusaurus", "start", "Docusaurus"),
    ("ng", "serve", "Angular"),
    ("wrangler", "dev", "Wrangler"),
    ("http-server", "", "http-server"),
    ("serve", "", "serve"),
    ("live-server", "", "live-server"),
    ("jupyter", "", "Jupyter"),
    ("jupyter-lab", "", "Jupyter"),
    ("jupyter-notebook", "", "Jupyter"),
    ("uvicorn", "", "Uvicorn"),
    ("gunicorn", "", "Gunicorn"),
    ("flask", "run", "Flask"),
    ("http", "", "Python http.server"),
    ("manage", "runserver", "Django"),
    ("rails", "server", "Rails"),
    ("rails", "s", "Rails"),
    ("puma", "", "Puma"),
    ("hugo", "server", "Hugo"),
    ("jekyll", "serve", "Jekyll"),
    ("mkdocs", "serve", "MkDocs"),
];

/// Never suggested as a runaway: builds and compilers are busy on purpose, agents and
/// editors work for the user.
const BUSY_ON_PURPOSE: &[&str] = &[
    "claude", "codex", "agy", "opencode", "cursor-agent", "gemini", "aider", "amp", "goose",
    "copilot", "rust-analyzer", "sourcekit-lsp", "gopls", "tsserver", "poo", "ffmpeg",
    "HandBrakeCLI", "xz", "zstd", "gzip", "tar", "rsync", "ditto", "git",
];

/// Idle means under this share of one core in the sample.
const IDLE_CPU: f64 = 1.0;
const DAEMON_MIN_AGE: u64 = 3600;
const DAEMON_MIN_MEMORY: u64 = 150_000_000;
const SERVER_MIN_AGE: u64 = 3 * 3600;
const RUNAWAY_CPU: f64 = 85.0;
const RUNAWAY_AVG: f64 = 60.0;
const RUNAWAY_MIN_AGE: u64 = 10 * 60;

fn has_arg(args: &[String], word: &str) -> bool {
    word.is_empty() || args.iter().skip(1).any(|a| a == word)
}

fn contains_arg(args: &[String], needle: &str) -> bool {
    needle.is_empty() || args.iter().any(|a| a.contains(needle))
}

/// Whether a process is worth suggesting, and as what, with its display name.
pub fn classify(p: &Info) -> Option<(Kind, String)> {
    if is_system(&p.exe) {
        return None;
    }
    if p.cpu < IDLE_CPU {
        if p.age_secs >= DAEMON_MIN_AGE && p.memory >= DAEMON_MIN_MEMORY {
            if let Some((_, _, label)) = DAEMONS.iter().find(|(t, w, _)| *t == p.tool && contains_arg(&p.args, w)) {
                return Some((Kind::Daemon, label.to_string()));
            }
        }
        if p.age_secs >= SERVER_MIN_AGE {
            if let Some((_, _, label)) = SERVERS.iter().find(|(t, w, _)| *t == p.tool && has_arg(&p.args, w)) {
                return Some((Kind::Server, label.to_string()));
            }
        }
        return None;
    }
    let busy = BUSY_ON_PURPOSE.contains(&p.tool.as_str())
        || BUSY_ON_PURPOSE.contains(&p.name.as_str())
        || procs::is_build_tool(&p.tool, &[])
        || procs::is_leaf(&p.tool);
    if !busy && p.cpu >= RUNAWAY_CPU && p.cpu_avg >= RUNAWAY_AVG && p.age_secs >= RUNAWAY_MIN_AGE {
        let label = app_of(&p.exe)
            .and_then(|a| a.file_stem().map(|s| s.to_string_lossy().to_string()))
            .unwrap_or_else(|| p.name.clone());
        return Some((Kind::Runaway, label));
    }
    None
}

/// macOS's own processes (and Poo): never suggested, never stopped. The interpreters macOS
/// ships (`/usr/bin/python3`) run the user's own scripts, so those count as the user's.
pub fn is_system(exe: &Path) -> bool {
    let s = exe.to_string_lossy();
    if s.is_empty() || s.contains("/Poo.app/") {
        return true;
    }
    if s.starts_with("/usr/local/") {
        return false;
    }
    let file = exe.file_name().map(|f| f.to_string_lossy().to_lowercase()).unwrap_or_default();
    let interpreter = file.starts_with("python") || matches!(file.as_str(), "ruby" | "perl" | "php" | "java");
    if interpreter && (s.starts_with("/usr/bin/") || s.starts_with("/Library/Developer/CommandLineTools/")) {
        return false;
    }
    ["/System/", "/usr/", "/bin/", "/sbin/", "/Library/Apple/", "/private/var/db/", "/Library/Developer/CommandLineTools/"]
        .iter()
        .any(|p| s.starts_with(p))
}

/// The outermost `.app` bundle a path is inside. An `.app` inside a framework (Homebrew's
/// `Python.framework/.../Python.app`) is a command-line tool's, not an app's.
pub fn app_of(exe: &Path) -> Option<PathBuf> {
    let mut acc = PathBuf::new();
    for c in exe.components() {
        acc.push(c);
        match acc.extension().and_then(|e| e.to_str()) {
            Some("app") => return Some(acc),
            Some("framework") => return None,
            _ => {}
        }
    }
    None
}

/// Processes worth closing, measured over `sample` (about a second gives a fair "now").
pub fn suggest(sample: Duration) -> Vec<Suggestion> {
    let Some(first) = os::snapshot() else { return vec![] };
    std::thread::sleep(sample);
    let Some(second) = os::snapshot() else { return vec![] };
    let now = crate::util::now().max(0) as u64;
    let secs = sample.as_secs_f64().max(0.1);
    let mut out = vec![];
    for s in second {
        let Some(before) = first.iter().find(|b| b.pid == s.pid && b.started == s.started) else { continue };
        let cpu = (s.cpu_ns.saturating_sub(before.cpu_ns)) as f64 / 1e9 / secs * 100.0;
        let age = now.saturating_sub(s.started);
        let cpu_avg = if age > 0 { s.cpu_ns as f64 / 1e9 / age as f64 * 100.0 } else { 0.0 };
        let maybe_idle = cpu < IDLE_CPU && age >= DAEMON_MIN_AGE.min(SERVER_MIN_AGE);
        let maybe_runaway = cpu >= RUNAWAY_CPU && cpu_avg >= RUNAWAY_AVG && age >= RUNAWAY_MIN_AGE;
        if !maybe_idle && !maybe_runaway {
            continue;
        }
        // Arguments only for what could match: they cost a syscall each.
        let args = os::args(s.pid).unwrap_or_default();
        let tool = procs::resolve_tool(&s.name, &args);
        let info = Info { name: s.name.clone(), tool: tool.clone(), args, exe: s.exe.clone(), age_secs: age, cpu, cpu_avg, memory: s.memory };
        let Some((kind, label)) = classify(&info) else { continue };
        let cwd = os::cwd(s.pid).filter(|c| c != Path::new("/")).map(|c| tilde(&c));
        out.push(Suggestion {
            pid: s.pid,
            started: s.started,
            name: s.name,
            tool,
            label,
            kind,
            app: app_of(&s.exe).map(|a| a.to_string_lossy().to_string()),
            cwd,
            age_secs: age,
            cpu: (cpu * 10.0).round() / 10.0,
            cpu_avg: (cpu_avg * 10.0).round() / 10.0,
            memory: s.memory,
        });
    }
    out.sort_by(|a, b| (a.kind as u8, std::cmp::Reverse(a.memory)).cmp(&(b.kind as u8, std::cmp::Reverse(b.memory))));
    out
}

/// Executables of the user's running processes.
pub fn running_exes() -> Vec<PathBuf> {
    os::snapshot().unwrap_or_default().into_iter().map(|s| s.exe).filter(|e| !e.as_os_str().is_empty()).collect()
}

/// Ask one process to stop (SIGTERM). Only the user's own, never macOS's, and only while
/// `started` still matches, so a pid the system gave to another process is left alone.
pub fn quit(pid: i32, started: u64) -> Result<(), String> {
    let s = os::one(pid).ok_or_else(|| format!("process {} is not running", pid))?;
    if s.started != started {
        return Err(format!("process {} is a different process now", pid));
    }
    if !s.mine {
        return Err(format!("process {} belongs to another user", pid));
    }
    if is_system(&s.exe) {
        return Err(format!("{} is part of macOS", s.name));
    }
    if pid == std::process::id() as i32 {
        return Err("poo does not stop itself".into());
    }
    let r = unsafe { libc::kill(pid, libc::SIGTERM) };
    if r != 0 {
        return Err(format!("could not stop {}: {}", s.name, std::io::Error::last_os_error()));
    }
    Ok(())
}

#[derive(Debug, Clone)]
struct Sample {
    pid: i32,
    started: u64,
    name: String,
    exe: PathBuf,
    cpu_ns: u64,
    memory: u64,
    mine: bool,
}

#[cfg(target_os = "macos")]
mod os {
    use super::Sample;
    use std::ffi::CStr;
    use std::path::PathBuf;

    #[repr(C)]
    struct Timebase {
        numer: u32,
        denom: u32,
    }
    extern "C" {
        fn mach_timebase_info(info: *mut Timebase) -> i32;
    }

    /// CPU times come in mach ticks (125/3 ns each on Apple silicon, 1 ns on Intel).
    fn timebase() -> (u64, u64) {
        let mut tb = Timebase { numer: 0, denom: 0 };
        unsafe { mach_timebase_info(&mut tb) };
        if tb.denom == 0 { (1, 1) } else { (tb.numer as u64, tb.denom as u64) }
    }

    pub fn one(pid: i32) -> Option<Sample> {
        let me = unsafe { libc::getuid() };
        let mut bsd: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of::<libc::proc_bsdinfo>() as i32;
        let r = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, &mut bsd as *mut _ as *mut libc::c_void, size) };
        if r != size {
            return None;
        }
        let mut ru: libc::rusage_info_v2 = unsafe { std::mem::zeroed() };
        let r = unsafe { libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V2, &mut ru as *mut _ as *mut libc::rusage_info_t) };
        if r != 0 {
            return None;
        }
        let (n, d) = timebase();
        let mut path = vec![0u8; 4096];
        let len = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr() as *mut libc::c_void, path.len() as u32) };
        let exe = if len > 0 { PathBuf::from(String::from_utf8_lossy(&path[..len as usize]).to_string()) } else { PathBuf::new() };
        let name = unsafe { CStr::from_ptr(bsd.pbi_name.as_ptr()) }.to_string_lossy().to_string();
        let name = if name.is_empty() { unsafe { CStr::from_ptr(bsd.pbi_comm.as_ptr()) }.to_string_lossy().to_string() } else { name };
        Some(Sample {
            pid,
            started: bsd.pbi_start_tvsec,
            name,
            exe,
            cpu_ns: ((ru.ri_user_time as u128 + ru.ri_system_time as u128) * n as u128 / d as u128) as u64,
            memory: ru.ri_phys_footprint,
            mine: bsd.pbi_uid == me,
        })
    }

    /// The user's own processes.
    pub fn snapshot() -> Option<Vec<Sample>> {
        let mut pids = vec![0i32; 8192];
        let n = unsafe { libc::proc_listallpids(pids.as_mut_ptr() as *mut libc::c_void, (pids.len() * 4) as i32) };
        if n <= 0 {
            return None;
        }
        pids.truncate(n as usize);
        Some(pids.into_iter().filter(|p| *p > 0).filter_map(one).filter(|s| s.mine).collect())
    }

    pub fn args(pid: i32) -> Option<Vec<String>> {
        crate::procs::args_of(pid).map(|(a, _)| a)
    }

    pub fn cwd(pid: i32) -> Option<PathBuf> {
        const PROC_PIDVNODEPATHINFO: i32 = 9;
        const VNODE_INFO_SIZE: usize = 152;
        const PATH_MAX: usize = 1024;
        let mut buf = vec![0u8; (VNODE_INFO_SIZE + PATH_MAX) * 2];
        let r = unsafe { libc::proc_pidinfo(pid, PROC_PIDVNODEPATHINFO, 0, buf.as_mut_ptr() as *mut libc::c_void, buf.len() as i32) };
        if r <= 0 {
            return None;
        }
        let s = CStr::from_bytes_until_nul(&buf[VNODE_INFO_SIZE..VNODE_INFO_SIZE + PATH_MAX]).ok()?;
        let s = s.to_string_lossy();
        (!s.is_empty()).then(|| PathBuf::from(s.to_string()))
    }
}

#[cfg(not(target_os = "macos"))]
mod os {
    use super::Sample;
    use std::path::PathBuf;

    pub fn one(_pid: i32) -> Option<Sample> {
        None
    }
    pub fn snapshot() -> Option<Vec<Sample>> {
        None
    }
    pub fn args(_pid: i32) -> Option<Vec<String>> {
        None
    }
    pub fn cwd(_pid: i32) -> Option<PathBuf> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(name: &str, args: &[&str], exe: &str, age: u64, cpu: f64, avg: f64, mem: u64) -> Info {
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        Info { name: name.into(), tool: procs::resolve_tool(name, &args), args, exe: exe.into(), age_secs: age, cpu, cpu_avg: avg, memory: mem }
    }

    #[test]
    fn an_idle_gradle_daemon_is_suggested() {
        let p = info("java", &["java", "-cp", "gradle-launcher.jar", "org.gradle.launcher.daemon.bootstrap.GradleDaemon", "8.7"],
                     "/opt/homebrew/opt/openjdk/bin/java", 5 * 3600, 0.0, 0.4, 900_000_000);
        assert_eq!(classify(&p), Some((Kind::Daemon, "Gradle".into())));
    }

    #[test]
    fn a_busy_or_young_daemon_is_not() {
        let args = ["java", "org.gradle.launcher.daemon.bootstrap.GradleDaemon"];
        assert_eq!(classify(&info("java", &args, "/opt/java", 5 * 3600, 40.0, 3.0, 900_000_000)), None);
        assert_eq!(classify(&info("java", &args, "/opt/java", 600, 0.0, 3.0, 900_000_000)), None);
        // The Gradle client that started a build is not the daemon.
        assert_eq!(classify(&info("java", &["java", "org.gradle.wrapper.GradleWrapperMain", "build"], "/opt/java", 5 * 3600, 0.0, 1.0, 900_000_000)), None);
    }

    #[test]
    fn a_dev_server_idle_for_hours_is_suggested() {
        let vite = info("node", &["node", "/w/app/node_modules/vite/bin/vite.js"], "/opt/homebrew/bin/node", 4 * 3600, 0.2, 0.5, 200_000_000);
        assert_eq!(classify(&vite), Some((Kind::Server, "Vite".into())));
        let next_build = info("node", &["node", "/w/app/node_modules/next/dist/bin/next", "build"], "/opt/homebrew/bin/node", 4 * 3600, 0.2, 0.5, 200_000_000);
        assert_eq!(classify(&next_build), None);
        let next_dev = info("node", &["node", "/w/app/node_modules/next/dist/bin/next", "dev"], "/opt/homebrew/bin/node", 4 * 3600, 0.2, 0.5, 200_000_000);
        assert_eq!(classify(&next_dev), Some((Kind::Server, "Next.js".into())));
        let fresh = info("node", &["node", "/w/app/node_modules/vite/bin/vite.js"], "/opt/homebrew/bin/node", 1800, 0.0, 0.5, 200_000_000);
        assert_eq!(classify(&fresh), None);
    }

    #[test]
    fn a_loop_on_a_full_core_is_a_runaway_but_builds_and_agents_are_not() {
        let looping = info("node", &["node", "scripts/watch.js"], "/opt/homebrew/bin/node", 3600, 99.0, 95.0, 80_000_000);
        assert_eq!(classify(&looping).map(|c| c.0), Some(Kind::Runaway));
        let helper = info("Google Chrome Helper (Renderer)", &[], "/Applications/Google Chrome.app/Contents/Frameworks/x.framework/Helpers/Google Chrome Helper (Renderer).app/Contents/MacOS/Google Chrome Helper (Renderer)", 3600, 100.0, 80.0, 500_000_000);
        assert_eq!(classify(&helper), Some((Kind::Runaway, "Google Chrome".into())));
        let rustc = info("rustc", &["rustc", "--crate-name", "x"], "/Users/u/.rustup/toolchains/x/bin/rustc", 3600, 100.0, 95.0, 1_000_000_000);
        assert_eq!(classify(&rustc), None);
        let agent = info("claude", &["claude"], "/Users/u/.local/bin/claude", 3600, 100.0, 90.0, 400_000_000);
        assert_eq!(classify(&agent), None);
        let spike = info("node", &["node", "x.js"], "/opt/homebrew/bin/node", 3600, 100.0, 5.0, 80_000_000);
        assert_eq!(classify(&spike), None);
    }

    #[test]
    fn macos_processes_are_never_suggested() {
        assert_eq!(classify(&info("mds_stores", &[], "/System/Library/Frameworks/CoreServices.framework/mds_stores", 9 * 3600, 100.0, 90.0, 1)), None);
        assert_eq!(classify(&info("launchd", &[], "/sbin/launchd", 9 * 3600, 100.0, 90.0, 1)), None);
        // macOS's python runs the user's own server.
        assert_eq!(classify(&info("python3", &["python3", "-m", "http.server"], "/usr/bin/python3", 9 * 3600, 0.0, 0.0, 1)),
                   Some((Kind::Server, "Python http.server".into())));
        assert!(!is_system(Path::new("/usr/local/bin/node")));
        assert!(is_system(Path::new("/Applications/Poo.app/Contents/Resources/bin/poo")));
    }

    #[test]
    fn the_outermost_app_owns_its_helpers() {
        assert_eq!(app_of(Path::new("/Applications/A.app/Contents/Frameworks/B.app/Contents/MacOS/B")), Some(PathBuf::from("/Applications/A.app")));
        assert_eq!(app_of(Path::new("/opt/homebrew/bin/node")), None);
        assert_eq!(app_of(Path::new("/opt/homebrew/Frameworks/Python.framework/Versions/3.13/Resources/Python.app/Contents/MacOS/Python")), None);
    }
}
