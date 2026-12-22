//! Wallpapers are left alone by default, also with Full Disk Access, which turns on the rules
//! that read other apps' containers. Emptying `path_excludes` in the config opts back in.
#![cfg(target_os = "macos")]

use poo::catalog;
use poo::config::Config;
use poo::scan::{self, ScanOptions};
use std::collections::BTreeSet;

#[test]
fn wallpapers_are_kept_unless_the_config_opts_in() {
    let base = std::env::temp_dir().join(format!("poo-wallpapers-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let base = std::fs::canonicalize(&base).unwrap();
    let home = base.join("home");
    let file = |rel: &str| {
        let p = home.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, vec![1u8; 300_000]).unwrap();
    };
    let caches = |id: &str| format!("Library/Containers/{}/Data/Library/Caches", id);
    let wallpapers = ["com.apple.wallpaper.agent", "com.apple.wallpaper.extension.image", "com.apple.Wallpaper-Settings.extension"];
    for id in wallpapers {
        file(&format!("{}/rendered.bmp", caches(id)));
    }
    file("Library/Containers/com.apple.wallpaper.extension.aerials/Data/tmp/download.mov");
    file("Library/Application Support/com.apple.wallpaper/aerials/videos/unused.mov");
    // Controls: the same two rules still find these.
    file(&format!("{}/blob", caches("com.example.notes")));
    file("Library/Containers/com.apple.geod/Data/tmp/blob");
    // A readable TCC folder is how poo knows it has Full Disk Access.
    std::fs::create_dir_all(home.join("Library/Application Support/com.apple.TCC")).unwrap();
    for d in ["tmp", "poo/config", "root"] {
        std::fs::create_dir_all(base.join(d)).unwrap();
    }

    std::env::set_var("HOME", &home);
    std::env::set_var("TMPDIR", base.join("tmp"));
    std::env::set_var("POO_HOME", base.join("poo"));
    std::env::set_var("POO_ISOLATED", "1");
    std::env::set_var("POO_NO_TELEMETRY", "1");
    std::env::remove_var("POO_STATE_DIR");
    std::env::remove_var("POO_CONFIG_DIR");

    let found = |sandbox_rule: &str| -> BTreeSet<String> {
        let config = format!("[scan]\nmin_item_bytes = 1000\n\n[rule_overrides.\"system.sandbox-caches\"]\nid = \"\"\nmin_bytes = 1000\n{}\n", sandbox_rule);
        std::fs::write(base.join("poo/config/config.toml"), config).unwrap();
        let cfg = Config::load().unwrap();
        let cat = catalog::load(&cfg);
        assert!(cat.rule("system.sandbox-caches").unwrap().enabled, "on with Full Disk Access");
        assert!(cat.rule("macos.apple-container-caches").unwrap().enabled, "on with Full Disk Access");
        let opts = ScanOptions { roots: Some(vec![base.join("root")]), no_providers: true, ..Default::default() };
        let prefix = format!("{}/", home.display());
        scan::scan(&cfg, &cat, &opts).items.iter().filter_map(|i| i.path.strip_prefix(&prefix).map(String::from)).collect()
    };
    let controls = BTreeSet::from([caches("com.example.notes"), "Library/Containers/com.apple.geod/Data/tmp".to_string()]);
    assert_eq!(found(""), controls, "no wallpaper by default");

    let opted_in: BTreeSet<String> = controls.into_iter().chain(wallpapers.map(caches)).collect();
    assert_eq!(found("path_excludes = []"), opted_in, "the config can opt in");
    let _ = std::fs::remove_dir_all(&base);
}
