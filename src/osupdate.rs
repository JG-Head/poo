//! A macOS update that is downloaded and prepared but not installed yet. It holds gigabytes
//! only macOS can give back (by installing it or dropping it), so Poo says so and nothing
//! more. Read from files every user can read: no network, no `softwareupdate`, no root.

use crate::util::system_time_secs;
use plist::Value;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::SystemTime;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingUpdate {
    pub version: String,
    pub build: String,
    /// The downloaded package alone. The prepared system, its snapshot and the Preboot
    /// copies take more, but nothing readable says how much.
    pub bytes: u64,
    pub prepared_at: i64,
    /// When macOS last recorded a failed update, if that was after preparing this one.
    pub failed_at: Option<i64>,
    /// A later version Software Update already offers instead.
    pub newer: Option<String>,
}

pub fn pending() -> Option<PendingUpdate> {
    pending_at(
        Path::new("/System/Library/CoreServices/SystemVersion.plist"),
        Path::new("/System/Volumes/Update/Update.plist"),
        Path::new("/Library/Preferences/com.apple.SoftwareUpdate.plist"),
    )
}

fn key<'a>(value: &'a Value, name: &str) -> Option<&'a Value> {
    value.as_dictionary()?.get(name)
}

fn string<'a>(value: &'a Value, name: &str) -> Option<&'a str> {
    key(value, name)?.as_string().filter(|s| !s.is_empty())
}

fn pending_at(system: &Path, update: &Path, preferences: &Path) -> Option<PendingUpdate> {
    let system = Value::from_file(system).ok()?;
    let running = string(&system, "ProductBuildVersion")?;
    let prepared = std::fs::metadata(update).ok()?.modified().ok()?;
    let update = Value::from_file(update).ok()?;
    // Prepared from another build: left over from an update that has since been installed.
    if string(&update, "BootedOSVersion")? != running {
        return None;
    }
    let data = Path::new(string(&update, "original-asset-path")?);
    let asset = data.parent()?;
    if !data.is_absolute() || data.file_name()?.to_str()? != "AssetData"
        || asset.extension()?.to_str()? != "asset"
        || asset.parent()?.file_name()?.to_str()? != "com_apple_MobileAsset_MacSoftwareUpdate"
        || !data.is_dir()
    {
        return None;
    }
    let info = Value::from_file(asset.join("Info.plist")).ok()?;
    let properties = key(&info, "MobileAssetProperties")?;
    let build = string(properties, "Build")?;
    let version = string(properties, "OSVersion")?;
    if build == running {
        return None;
    }

    let preferences = Value::from_file(preferences).ok();
    let failed_at = preferences.as_ref()
        .and_then(|p| key(p, "DDMPersistedErrorKey"))
        .and_then(|e| string(e, "timestamp"))
        .and_then(|t| plist::Date::from_xml_format(t).ok())
        .map(SystemTime::from)
        .filter(|t| *t > prepared)
        .map(system_time_secs);
    let newer = preferences.as_ref()
        .and_then(|p| key(p, "RecommendedUpdates"))
        .and_then(Value::as_array)
        .into_iter().flatten()
        .filter(|v| key(v, "MobileSoftwareUpdate").and_then(Value::as_boolean) == Some(true))
        .filter_map(|v| string(v, "Display Version"))
        .find(|v| *v != version)
        .map(str::to_owned);

    Some(PendingUpdate {
        version: version.into(),
        build: build.into(),
        bytes: crate::apps::du(asset),
        prepared_at: system_time_secs(prepared),
        failed_at,
        newer,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, File, FileTimes};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, UNIX_EPOCH};

    const PREPARED_AT: u64 = 1_797_258_463;

    fn fixture(running: &str, booted: &str, build: Option<&str>, failure: &str) -> Option<PendingUpdate> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "poo-osupdate-{}-{}-{}", std::process::id(), crate::util::now(),
            NEXT.fetch_add(1, Ordering::Relaxed),
        ));
        let system = root.join("SystemVersion.plist");
        let update = root.join("Update.plist");
        let preferences = root.join("com.apple.SoftwareUpdate.plist");
        let asset = root.join("com_apple_MobileAsset_MacSoftwareUpdate/prepared.asset");
        let data = asset.join("AssetData");
        fs::create_dir_all(&data).unwrap();
        fs::write(data.join("payload"), vec![1; 8192]).unwrap();
        let write = |path: &Path, dict: &str| {
            fs::write(path, format!(r#"<?xml version="1.0"?><plist version="1.0"><dict>{dict}</dict></plist>"#)).unwrap();
        };
        write(&system, &format!("<key>ProductBuildVersion</key><string>{running}</string>"));
        write(&update, &format!(
            "<key>BootedOSVersion</key><string>{booted}</string><key>original-asset-path</key><string>{}</string>",
            data.display().to_string().replace('&', "&amp;").replace('<', "&lt;"),
        ));
        File::options().write(true).open(&update).unwrap()
            .set_times(FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_secs(PREPARED_AT))).unwrap();
        if let Some(build) = build {
            write(&asset.join("Info.plist"), &format!(
                "<key>MobileAssetProperties</key><dict><key>Build</key><string>{build}</string><key>OSVersion</key><string>27.2.1</string></dict>",
            ));
        }
        write(&preferences, &format!(
            "<key>DDMPersistedErrorKey</key><dict><key>timestamp</key><string>{failure}</string></dict>
             <key>RecommendedUpdates</key><array>
               <dict><key>Display Version</key><string>99.0</string></dict>
               <dict><key>MobileSoftwareUpdate</key><true/><key>Display Version</key><string>27.2.1</string></dict>
               <dict><key>MobileSoftwareUpdate</key><true/><key>Display Version</key><string>27.3</string></dict>
             </array>",
        ));
        pending_at(&system, &update, &preferences)
    }

    #[test]
    fn prepared_update() {
        let update = fixture("25G83", "25G83", Some("26B131"), "2026-12-15T15:47:48+01:00").unwrap();
        assert_eq!(update.version, "27.2.1");
        assert_eq!(update.build, "26B131");
        assert!(update.bytes > 0);
        assert_eq!(update.prepared_at, PREPARED_AT as i64);
        assert_eq!(update.failed_at, Some(1_797_346_068));
        assert_eq!(update.newer.as_deref(), Some("27.3"));
    }

    #[test]
    fn already_installed() {
        assert!(fixture("26B131", "26B131", Some("26B131"), "").is_none());
    }

    #[test]
    fn different_booted_build() {
        assert!(fixture("25G83", "25G82", Some("26B131"), "").is_none());
    }

    #[test]
    fn missing_asset_info() {
        assert!(fixture("25G83", "25G83", None, "").is_none());
    }

    #[test]
    fn ignores_older_failure() {
        let update = fixture("25G83", "25G83", Some("26B131"), "2026-12-13T15:47:48+01:00").unwrap();
        assert_eq!(update.failed_at, None);
    }
}
