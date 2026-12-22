//! Started by the app or launchd, poo has only the system folders on PATH. git runs the
//! Git LFS filter by name, so poo's git must get the tool PATH or every LFS checkout reads
//! as "could not read git status" (and a worktree poo should clean is left).
#![cfg(unix)]

use poo::providers::git;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

#[test]
fn lfs_checkouts_read_right_from_a_minimal_path() {
    let base = std::env::temp_dir().join(format!("poo-lfs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let base = std::fs::canonicalize(&base).unwrap();
    let home = base.join("home");
    let bin = home.join(".local/bin");
    let repo = home.join("dev/repo");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(&repo).unwrap();
    // Stands in for git-lfs: passes content through, as git expects of a filter.
    std::fs::write(bin.join("git-lfs"), "#!/bin/sh\ncat\n").unwrap();
    std::fs::set_permissions(bin.join("git-lfs"), std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(
        home.join(".gitconfig"),
        "[filter \"lfs\"]\n\tclean = git-lfs clean -- %f\n\tsmudge = git-lfs smudge -- %f\n\trequired = true\n[user]\n\tname = t\n\temail = t@t\n",
    )
    .unwrap();
    // The setup commits with the PATH poo's git gets, so both find the same git-lfs: the
    // fake one here, or a real one beside git (Linux runners have /usr/bin/git-lfs).
    std::env::set_var("HOME", &home);
    std::env::set_var("PATH", "/usr/bin:/bin:/usr/sbin:/sbin");
    std::env::set_var("GIT_CONFIG_NOSYSTEM", "1");
    let git_bin = poo::util::which("git").expect("git");
    let full_path = poo::util::tool_path(&git_bin.to_string_lossy());
    let run = |dir: &Path, args: &[&str]| {
        let out = Command::new(&git_bin)
            .args(["-c", "init.defaultBranch=main", "-c", "commit.gpgsign=false"])
            .args(args)
            .current_dir(dir)
            .env("HOME", &home)
            .env("PATH", &full_path)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        assert!(out.status.success(), "git {:?}: {}", args, String::from_utf8_lossy(&out.stderr));
    };
    run(&repo, &["init", "-q"]);
    std::fs::write(repo.join(".gitattributes"), "*.bin filter=lfs\n").unwrap();
    std::fs::write(repo.join("a.bin"), "data\n").unwrap();
    run(&repo, &["add", "."]);
    run(&repo, &["commit", "-qm", "init"]);
    // Touched, not changed: git must run the filter to see it is the same.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    std::fs::write(repo.join("a.bin"), "data\n").unwrap();

    let state = git::dirty_state(&repo, &[]).expect("git status reads with the filter found");
    assert!(!state.is_dirty(), "a touched LFS file is not an edit");
    std::fs::write(repo.join("a.bin"), "edited\n").unwrap();
    assert!(git::dirty_state(&repo, &[]).expect("reads").is_dirty(), "a real edit is");
    let _ = std::fs::remove_dir_all(&base);
}
