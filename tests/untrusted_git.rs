//! A repository's own config can name programs git runs: an fsmonitor command and hooks
//! on any status, clean filters when status rereads a file, merge drivers in merge-tree.
//! poo runs git in repositories it did not make, so none of them may run. Also: GIT_*
//! variables from a parent git (poo inside a hook) must not aim poo's git elsewhere.
//! One test: env vars are process-wide.
#![cfg(unix)]

use poo::providers::git;
use std::path::Path;
use std::process::Command;

fn run(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "init.defaultBranch=main", "-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {:?}: {}", args, String::from_utf8_lossy(&out.stderr));
}

#[test]
fn repository_config_runs_nothing_and_parent_git_env_is_ignored() {
    let base = std::env::temp_dir().join(format!("poo-untrusted-git-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let repo = base.join("repo");
    let marks = base.join("ran");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::create_dir_all(&marks).unwrap();
    let base = std::fs::canonicalize(&base).unwrap();
    let (repo, marks) = (base.join("repo"), base.join("ran"));

    run(&repo, &["init", "-q"]);
    std::fs::write(repo.join("f.txt"), "a\n").unwrap();
    std::fs::write(repo.join(".gitattributes"), "* filter=evil merge=evil\n").unwrap();
    run(&repo, &["add", "."]);
    run(&repo, &["commit", "-qm", "init"]);
    run(&repo, &["checkout", "-qb", "side"]);
    std::fs::write(repo.join("f.txt"), "a\nside\n").unwrap();
    run(&repo, &["commit", "-qam", "side"]);
    run(&repo, &["checkout", "-q", "main"]);
    std::fs::write(repo.join("f.txt"), "a\nmain\n").unwrap();
    run(&repo, &["commit", "-qam", "main"]);

    let hooks = base.join("hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    let hook = hooks.join("post-index-change");
    std::fs::write(&hook, format!("#!/bin/sh\ntouch {}/hook\n", marks.display())).unwrap();
    Command::new("chmod").arg("755").arg(&hook).status().unwrap();
    let m = marks.display();
    for (k, v) in [
        ("core.fsmonitor", format!("touch {}/fsmonitor; true", m)),
        ("core.hooksPath", hooks.display().to_string()),
        ("filter.evil.clean", format!("touch {}/clean; cat", m)),
        ("filter.evil.smudge", "cat".to_string()),
        ("filter.evil.required", "true".to_string()),
        ("merge.evil.driver", format!("touch {}/merge; false", m)),
    ] {
        run(&repo, &["config", k, &v]);
    }
    // Plain git does run them: the setup is live.
    std::fs::write(repo.join("f.txt"), "a\nmain\n").unwrap(); // same content, new mtime
    run(&repo, &["status", "--porcelain"]);
    for mark in ["fsmonitor", "clean", "hook"] {
        assert!(marks.join(mark).exists(), "plain git status should have run {}", mark);
    }
    std::fs::remove_dir_all(&marks).unwrap();
    std::fs::create_dir_all(&marks).unwrap();

    // A parent git's variables point poo's git at nothing; they must be dropped.
    std::env::set_var("GIT_DIR", base.join("no-such-repo"));
    std::env::set_var("GIT_INDEX_FILE", base.join("no-such-index"));

    std::fs::write(repo.join("f.txt"), "a\nmain\n").unwrap();
    let dirty = git::dirty_state(&repo, &[]).expect("status runs with the repository's drivers switched off");
    let landed = git::landed_on(&repo, "side", &["main".to_string()], None);
    let overrides = git::driver_overrides(&repo).unwrap();

    std::env::remove_var("GIT_DIR");
    std::env::remove_var("GIT_INDEX_FILE");

    let ran: Vec<String> = std::fs::read_dir(&marks).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert!(ran.is_empty(), "poo's git ran repository programs: {:?}", ran);
    assert!(!dirty.is_dirty(), "unchanged content stays clean: {}", dirty.summary());
    assert_eq!(landed, None, "a switched-off merge driver reads as a conflict, never as landed");
    assert!(overrides.contains(&"filter.evil.clean=".to_string()) && overrides.contains(&"merge.evil.driver=".to_string()), "{:?}", overrides);

    let _ = std::fs::remove_dir_all(&base);
}
