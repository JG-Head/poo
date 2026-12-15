//! Chats open in Orca, the agent app. Orca stops an agent's process once its chat goes quiet,
//! and keeps the chat: the checkout is still where that chat resumes, with no process in it
//! for `procs` to see. So poo asks Orca itself (`orca agent list`, which also lists
//! chats whose workspace its sidebar hides) before it offers or
//! removes a whole worktree. Build output inside one is not held: it only costs a rebuild.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What Orca says it has open.
#[derive(Debug, Clone, PartialEq)]
pub enum Orca {
    /// Not installed: nothing to ask.
    Absent,
    /// Checkouts with an open chat or agent terminal, and what is open there.
    Open(Vec<(PathBuf, String)>),
    /// Installed, but it gave no usable answer (not running, too old, timed out).
    Silent,
}

/// Same age `clean` allows its process list.
const FRESH: Duration = Duration::from_secs(2);

static LAST: Mutex<Option<(Instant, Arc<Orca>)>> = Mutex::new(None);

/// What Orca has open now; an answer up to two seconds old is reused.
pub fn read() -> Arc<Orca> {
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, orca)) = last.as_ref() {
        if at.elapsed() < FRESH {
            return orca.clone();
        }
    }
    let orca = Arc::new(ask());
    *last = Some((Instant::now(), orca.clone()));
    orca
}

fn ask() -> Orca {
    // Elsewhere `orca` is usually the GNOME screen reader.
    if !cfg!(target_os = "macos") {
        return Orca::Absent;
    }
    let app = PathBuf::from("Applications/Orca.app/Contents/Resources/bin/orca");
    let Some(bin) = crate::util::which("orca").or_else(|| [Path::new("/").join(&app), crate::util::home().join(&app)].into_iter().find(|p| p.is_file())) else {
        return Orca::Absent;
    };
    // This Mac's own Orca, whatever server the shell poo runs in points at.
    let cmd = [&*bin.to_string_lossy(), "agent", "list", "--json", "--environment", "local"];
    crate::util::run_capture(&cmd, 10).and_then(|out| parse(&out)).map_or(Orca::Silent, Orca::Open)
}

/// None when the answer does not cover every checkout on this Mac.
fn parse(out: &str) -> Option<Vec<(PathBuf, String)>> {
    let v: Value = serde_json::from_str(out).ok()?;
    let r = v.get("result").filter(|_| v.get("ok") == Some(&Value::Bool(true)))?;
    let local_omitted = r.pointer("/hostScope/omittedHostIds").and_then(Value::as_array).is_some_and(|h| h.iter().any(|h| h == "local"));
    if r.get("truncated") == Some(&Value::Bool(true)) || local_omitted {
        return None;
    }
    let mut open = vec![];
    for a in r.get("agents")?.as_array()? {
        // `<repo id>::<path>`; a folder workspace has no checkout of its own. Listed means
        // open, whatever its state: a chat that is "done" waits for its next message.
        let Some((_, path)) = a.get("worktreeId")?.as_str()?.split_once("::") else { continue };
        let path = PathBuf::from(path);
        let text = |k: &str, or: &str| a.get(k).and_then(Value::as_str).unwrap_or(or).to_string();
        open.push((std::fs::canonicalize(&path).unwrap_or(path), format!("{} {}", text("agent", "agent"), text("kind", "chat"))));
    }
    Some(open)
}

impl Orca {
    /// Why the checkout at `path` must stay: something is open in it, or it is one Orca made
    /// and Orca cannot say.
    pub fn holds(&self, path: &Path) -> Option<String> {
        let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        match self {
            Orca::Absent => None,
            Orca::Open(list) => list.iter().find(|(p, _)| p.starts_with(&path)).map(|(_, what)| format!("open in Orca ({})", what)),
            Orca::Silent => path
                .to_string_lossy()
                .contains("/orca/workspaces/")
                .then(|| "Orca made this checkout and is not answering, so a chat may still be open in it".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(agents: &str, extra: &str) -> String {
        format!(r#"{{"ok":true,"result":{{"agents":[{}],"truncated":false{}}}}}"#, agents, extra)
    }

    #[test]
    fn any_listed_chat_holds_its_checkout() {
        for state in ["working", "waiting", "blocked", "done"] {
            let out = list(&format!(r#"{{"worktreeId":"id::/w/a","kind":"chat","agent":"claude","state":"{}"}},{{"worktreeId":"folder:x","kind":"chat"}}"#, state), "");
            let orca = Orca::Open(parse(&out).unwrap());
            assert_eq!(orca.holds(Path::new("/w/a")).as_deref(), Some("open in Orca (claude chat)"), "{}", state);
            assert_eq!(orca.holds(Path::new("/w/ab")), None);
        }
    }

    #[test]
    fn partial_answers_are_no_answer() {
        assert_eq!(parse("not json"), None);
        assert_eq!(parse(r#"{"ok":false,"error":{"code":"runtime_unavailable"}}"#), None);
        assert_eq!(parse(r#"{"ok":true,"result":{"agents":[],"truncated":true}}"#), None);
        assert_eq!(parse(&list("", r#","hostScope":{"omittedHostIds":["local"]}"#)), None);
        assert_eq!(parse(&list(r#"{"kind":"chat"}"#, "")), None, "a chat poo cannot place");
        assert_eq!(parse(&list("", "")), Some(vec![]));
    }

    #[test]
    fn a_silent_orca_holds_only_the_checkouts_it_made() {
        assert!(Orca::Silent.holds(Path::new("/Users/u/orca/workspaces/repo/trout")).is_some());
        assert_eq!(Orca::Silent.holds(Path::new("/Users/u/dev/repo-wt")), None);
        assert_eq!(Orca::Absent.holds(Path::new("/Users/u/orca/workspaces/repo/trout")), None);
    }
}
