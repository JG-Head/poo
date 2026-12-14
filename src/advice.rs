//! Background review: a coding agent (Claude Code or Codex, run headless) looks at the items
//! poo can't judge on its own (check-first items and big folders no rule explains) and gives
//! each a verdict: safe, keep or unsure, with one line of why. Poo stores the verdicts in its
//! state folder and shows them beside the items. It never cleans because of them: the agent
//! gets read-only tools only, and cleaning stays with the user.

use crate::catalog::Catalog;
use crate::config::{state_dir, Config};
use crate::model::{Item, Report, Tier};
use crate::util::{home, now, which};
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    /// Nothing unique would be lost: rebuildable, re-downloadable or abandoned.
    Safe,
    /// Holds work or data that would not come back, or is in use.
    Keep,
    Unsure,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Opinion {
    pub id: String,
    pub path: String,
    pub bytes: u64,
    pub verdict: Verdict,
    pub reason: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Advice {
    /// When the opinions below were given.
    pub at: Option<i64>,
    /// When a review last started, successful or not (once a day in the background).
    pub attempted_at: Option<i64>,
    pub agent: Option<String>,
    pub opinions: Vec<Opinion>,
    /// Why the last attempt failed; the opinions from before stay.
    pub error: Option<String>,
}

/// What `run` did.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case", tag = "status")]
pub enum Outcome {
    Reviewed { agent: String, asked: usize, safe: usize, keep: usize, unsure: usize, safe_bytes: u64 },
    Skipped { reason: String },
}

pub struct Options {
    pub agent: Option<String>,
    pub limit: usize,
    pub timeout: Duration,
    /// Background run: only when turned on, once a day, and not on a low battery.
    pub auto: bool,
    /// Language for the reasons ("es", "de"...); English when unset.
    pub lang: Option<String>,
}

const MIN_BYTES: u64 = 100_000_000;
const AUTO_EVERY: i64 = 24 * 3600;
const MIN_BATTERY: u32 = 30;
/// poo's MCP tools the agent may call; all read-only.
const POO_TOOLS: [&str; 6] = ["overview", "list_items", "inspect", "explain_path", "projects", "catalog"];

pub fn path() -> PathBuf {
    state_dir().join("advice.json")
}

pub fn load() -> Option<Advice> {
    serde_json::from_slice(&std::fs::read(path()).ok()?).ok()
}

fn save(a: &Advice) -> Result<()> {
    std::fs::create_dir_all(state_dir())?;
    let tmp = path().with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(a)?)?;
    std::fs::rename(tmp, path())?;
    Ok(())
}

pub fn clear() -> Result<()> {
    match std::fs::remove_file(path()) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// Items poo leaves to judgment: check-first items and big folders no rule explains.
pub fn candidates(r: &Report, limit: usize) -> Vec<&Item> {
    let mut v: Vec<&Item> = r
        .items
        .iter()
        .filter(|i| (i.tier == Tier::Review || i.bucket == "other") && i.total_bytes >= MIN_BYTES && !i.path.contains("://"))
        .collect();
    v.sort_by(|a, b| b.total_bytes.cmp(&a.total_bytes));
    v.truncate(limit);
    v
}

/// Which agent runs: the one asked for, `agents.review_with`, else Claude Code, else Codex.
pub fn pick_agent(cfg: &Config, asked: Option<&str>) -> Result<(String, PathBuf)> {
    let wanted = asked.map(String::from).or_else(|| Some(cfg.agents.review_with.clone()).filter(|s| !s.is_empty()));
    let order: Vec<&str> = match wanted.as_deref() {
        Some(a @ ("claude" | "codex")) => vec![a],
        Some(other) => bail!("unknown agent `{}`: use claude or codex", other),
        None => vec!["claude", "codex"],
    };
    for a in order {
        if let Some(p) = which(a) {
            return Ok((a.to_string(), p));
        }
    }
    bail!("no coding agent found: install Claude Code (claude) or Codex (codex)")
}

pub fn prompt(items: &[&Item], cat: &Catalog, lang: Option<&str>) -> String {
    let mut facts = String::new();
    for (n, i) in items.iter().enumerate() {
        facts.push_str(&format!("\n### Item {}\n{}", n + 1, crate::ask::item_facts(i, cat)));
    }
    let lang = lang.filter(|l| !l.is_empty() && !l.starts_with("en")).map(|l| format!(" Write each reason in the language with code `{}`.", l)).unwrap_or_default();
    format!(
        "You are helping poo, a disk-space tool on this Mac, judge items it can't classify on its own. The user is not watching: work quietly and answer once.\n\nFor each item below decide:\n- safe: nothing unique would be lost if it went (rebuildable output, a cache, something re-downloadable, or work that is clearly abandoned and already pushed or merged).\n- keep: it holds work or data that would not come back (uncommitted or unpushed work, documents, databases, local config, models or datasets that took effort to get), or it is in active use.\n- unsure: you can't tell from what you can see.\nPrefer unsure over guessing.\n\nRules: you are read-only. Do not create, change, move or delete anything, and do not clean anything. Look with your file tools (list folders, read small text files such as README, package.json, .git/HEAD, config) and poo's read-only tools (inspect <id>, explain_path, projects). Stay within these paths. Spend at most a few tool calls per item.\n\nAnswer only with the JSON object the schema describes: one opinion per item, with its poo id, the verdict and one short sentence of why.{lang}\n\nItems:{facts}"
    )
}

fn schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["opinions"],
        "properties": {
            "opinions": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["id", "verdict", "reason"],
                    "properties": {
                        "id": {"type": "string"},
                        "verdict": {"type": "string", "enum": ["safe", "keep", "unsure"]},
                        "reason": {"type": "string"}
                    }
                }
            }
        }
    })
}

/// `pmset -g batt`: on battery and below `MIN_BATTERY` percent.
fn low_battery() -> bool {
    let Ok(o) = Command::new("/usr/bin/pmset").args(["-g", "batt"]).output() else { return false };
    let s = String::from_utf8_lossy(&o.stdout);
    on_low_battery(&s)
}

fn on_low_battery(pmset: &str) -> bool {
    if !pmset.contains("'Battery Power'") {
        return false;
    }
    let pct = pmset.split(|c: char| c.is_whitespace() || c == ';').find_map(|w| w.strip_suffix('%')?.parse::<u32>().ok());
    pct.is_some_and(|p| p < MIN_BATTERY)
}

/// Runs a command with a time limit, reading its output as it goes (a full pipe would
/// otherwise stall it). Returns stdout; fails with the tail of stderr.
fn run_with_timeout(mut cmd: Command, timeout: Duration) -> Result<String> {
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().context("couldn't start the agent")?;
    let mut so = child.stdout.take().unwrap();
    let mut se = child.stderr.take().unwrap();
    let out = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = so.read_to_string(&mut s);
        s
    });
    let err = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = se.read_to_string(&mut s);
        s
    });
    let start = Instant::now();
    let status = loop {
        if let Some(st) = child.try_wait()? {
            break st;
        }
        if start.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            bail!("the agent took longer than {} s and was stopped", timeout.as_secs());
        }
        std::thread::sleep(Duration::from_millis(250));
    };
    let stdout = out.join().unwrap_or_default();
    let stderr = err.join().unwrap_or_default();
    if !status.success() {
        let tail: String = stderr.trim().chars().rev().take(400).collect::<Vec<_>>().into_iter().rev().collect();
        let detail = if tail.is_empty() { stdout.trim().chars().take(400).collect() } else { tail };
        bail!("the agent failed ({}): {}", status, detail);
    }
    Ok(stdout)
}

fn poo_exe() -> String {
    std::env::current_exe().map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|_| "poo".into())
}

fn ask_claude(bin: &PathBuf, prompt: &str, timeout: Duration) -> Result<Value> {
    let mcp = json!({"mcpServers": {"poo": {"command": poo_exe(), "args": ["mcp"], "env": {"POO_MCP_READ_ONLY": "1"}}}});
    let mut allowed = vec!["Read".to_string(), "Glob".into(), "Grep".into()];
    allowed.extend(POO_TOOLS.iter().map(|t| format!("mcp__poo__{}", t)));
    let mut cmd = Command::new(bin);
    cmd.current_dir(home())
        .env("PATH", crate::util::tool_path(&bin.to_string_lossy()))
        .args(["-p", prompt, "--output-format", "json", "--no-session-persistence", "--strict-mcp-config"])
        .args(["--json-schema", &schema().to_string()])
        // Only read tools exist in this session; anything else is denied without asking.
        .args(["--tools", "Read,Glob,Grep"])
        .arg("--allowedTools")
        .args(&allowed)
        .args(["--mcp-config", &mcp.to_string()]);
    let out = run_with_timeout(cmd, timeout)?;
    let v: Value = serde_json::from_str(out.trim()).context("the agent's answer isn't JSON")?;
    if v.get("is_error").and_then(Value::as_bool) == Some(true) {
        bail!("the agent failed: {}", v.get("result").and_then(Value::as_str).unwrap_or("no detail"));
    }
    if let Some(s) = v.get("structured_output").filter(|s| s.is_object()) {
        return Ok(s.clone());
    }
    parse_text(v.get("result").and_then(Value::as_str).unwrap_or(""))
}

fn ask_codex(bin: &PathBuf, prompt: &str, timeout: Duration) -> Result<Value> {
    let dir = state_dir();
    std::fs::create_dir_all(&dir)?;
    let schema_file = dir.join("advice-schema.json");
    let answer = dir.join("advice-answer.txt");
    std::fs::write(&schema_file, schema().to_string())?;
    let _ = std::fs::remove_file(&answer);
    let mut cmd = Command::new(bin);
    cmd.current_dir(home())
        .env("PATH", crate::util::tool_path(&bin.to_string_lossy()))
        .args(["exec", "--sandbox", "read-only", "--ephemeral", "--skip-git-repo-check"])
        .arg("-C")
        .arg(home())
        .arg("--output-schema")
        .arg(&schema_file)
        .arg("-o")
        .arg(&answer)
        // poo's server, if the user registered one, answers read-only here.
        .args(["-c", &format!("mcp_servers.poo.command={}", json!(poo_exe())), "-c", "mcp_servers.poo.args=[\"mcp\"]", "-c", "mcp_servers.poo.env={POO_MCP_READ_ONLY=\"1\"}"])
        .arg(prompt);
    run_with_timeout(cmd, timeout)?;
    let text = std::fs::read_to_string(&answer).context("the agent gave no answer")?;
    let _ = std::fs::remove_file(&answer);
    let _ = std::fs::remove_file(&schema_file);
    parse_text(&text)
}

/// The JSON object in an answer, with or without a code fence around it.
fn parse_text(s: &str) -> Result<Value> {
    let s = s.trim();
    let (a, b) = (s.find('{'), s.rfind('}'));
    match (a, b) {
        (Some(a), Some(b)) if b > a => serde_json::from_str(&s[a..=b]).context("the agent's answer isn't JSON"),
        _ => Err(anyhow!("the agent's answer has no JSON")),
    }
}

/// Matches the agent's answer to the items asked about; unknown ids are dropped.
fn opinions(answer: &Value, items: &[&Item]) -> Vec<Opinion> {
    let mut out = vec![];
    for o in answer.get("opinions").and_then(Value::as_array).into_iter().flatten() {
        let id = o.get("id").and_then(Value::as_str).unwrap_or("");
        let Some(i) = items.iter().find(|i| i.id == id) else { continue };
        let verdict = match o.get("verdict").and_then(Value::as_str) {
            Some("safe") => Verdict::Safe,
            Some("keep") => Verdict::Keep,
            _ => Verdict::Unsure,
        };
        if out.iter().any(|x: &Opinion| x.id == i.id) {
            continue;
        }
        let reason: String = o.get("reason").and_then(Value::as_str).unwrap_or("").trim().chars().take(300).collect();
        out.push(Opinion { id: i.id.clone(), path: i.path.clone(), bytes: i.total_bytes, verdict, reason });
    }
    out
}

pub fn run(cfg: &Config, cat: &Catalog, r: &Report, o: &Options) -> Result<Outcome> {
    let mut advice = load().unwrap_or_default();
    if o.auto {
        if !cfg.agents.review_when_low {
            return Ok(Outcome::Skipped { reason: "off".into() });
        }
        if advice.attempted_at.is_some_and(|t| now() - t < AUTO_EVERY) {
            return Ok(Outcome::Skipped { reason: "today".into() });
        }
        if low_battery() {
            return Ok(Outcome::Skipped { reason: "battery".into() });
        }
    }
    let items = candidates(r, o.limit);
    if items.is_empty() {
        return Ok(Outcome::Skipped { reason: "nothing".into() });
    }
    let (agent, bin) = pick_agent(cfg, o.agent.as_deref())?;
    advice.attempted_at = Some(now());
    save(&advice)?;
    let text = prompt(&items, cat, o.lang.as_deref());
    let answer = match agent.as_str() {
        "codex" => ask_codex(&bin, &text, o.timeout),
        _ => ask_claude(&bin, &text, o.timeout),
    };
    let answer = match answer {
        Ok(a) => a,
        Err(e) => {
            advice.error = Some(format!("{:#}", e));
            save(&advice)?;
            return Err(e);
        }
    };
    let fresh = opinions(&answer, &items);
    // Items asked about again get their new opinion; others keep theirs while they exist.
    advice.opinions.retain(|x| !items.iter().any(|i| i.id == x.id) && r.items.iter().any(|i| i.id == x.id));
    advice.opinions.extend(fresh.iter().cloned());
    advice.opinions.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    advice.at = Some(now());
    advice.agent = Some(agent.clone());
    advice.error = None;
    save(&advice)?;
    let count = |v: Verdict| fresh.iter().filter(|x| x.verdict == v).count();
    Ok(Outcome::Reviewed {
        agent,
        asked: items.len(),
        safe: count(Verdict::Safe),
        keep: count(Verdict::Keep),
        unsure: count(Verdict::Unsure),
        safe_bytes: fresh.iter().filter(|x| x.verdict == Verdict::Safe).map(|x| x.bytes).sum(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_battery() {
        let ac = "Now drawing from 'AC Power'\n -InternalBattery-0 (id=1)\t12%; charging; 2:00 remaining present: true";
        let low = "Now drawing from 'Battery Power'\n -InternalBattery-0 (id=1)\t25%; discharging; 1:10 remaining present: true";
        let ok = "Now drawing from 'Battery Power'\n -InternalBattery-0 (id=1)\t80%; discharging; 5:10 remaining present: true";
        assert!(!on_low_battery(ac));
        assert!(on_low_battery(low));
        assert!(!on_low_battery(ok));
        assert!(!on_low_battery("Now drawing from 'Battery Power'"));
    }

    #[test]
    fn parses_fenced_answers() {
        let v = parse_text("Here you go:\n```json\n{\"opinions\": []}\n```").unwrap();
        assert!(v["opinions"].as_array().unwrap().is_empty());
        assert!(parse_text("no idea").is_err());
    }

    #[test]
    fn keeps_only_asked_items() {
        let mk = |id: &str| {
            let mut i: Item = serde_json::from_value(json!({
                "id": id, "path": format!("/x/{}", id), "name": id, "rule": "r", "bucket": "other", "group": "g",
                "bytes": 1, "total_bytes": 500_000_000u64, "files": 1, "tier": "review", "cost": "none",
                "reasons": [], "action": {"kind": "delete"}
            }))
            .unwrap();
            i.total_bytes = 500_000_000;
            i
        };
        let (a, b) = (mk("a"), mk("b"));
        let items = vec![&a, &b];
        let answer = json!({"opinions": [
            {"id": "a", "verdict": "safe", "reason": "a cache"},
            {"id": "zzz", "verdict": "safe", "reason": "not asked"},
            {"id": "b", "verdict": "maybe", "reason": "odd verdict"},
            {"id": "a", "verdict": "keep", "reason": "duplicate"}
        ]});
        let got = opinions(&answer, &items);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].verdict, Verdict::Safe);
        assert_eq!(got[1].verdict, Verdict::Unsure);
    }
}
