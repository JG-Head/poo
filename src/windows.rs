//! Experimental Windows support: the few Unix calls poo makes, answered the Windows way.
//!
//! On Windows poo scans and reports; it never deletes. `clean::floor_check` refuses every item
//! with `NOT_ON_WINDOWS`, and the deleting primitives in `delete` fail the same way, so nothing
//! here has to be exact for safety. What these shims cannot know they leave neutral: no
//! device or inode numbers (the walk never follows a junction or symlink, so it never leaves
//! the volume), and every file counts as linked once.

use std::ffi::OsStr;
use std::path::Path;

/// `std::os::unix::fs::MetadataExt`, as far as poo uses it.
pub trait MetadataExt {
    fn dev(&self) -> u64;
    fn ino(&self) -> u64;
    fn nlink(&self) -> u64;
    /// 512-byte blocks: the logical size rounded up (Windows does not report what is allocated).
    fn blocks(&self) -> u64;
    fn mtime(&self) -> i64;
    fn mtime_nsec(&self) -> i64;
}

impl MetadataExt for std::fs::Metadata {
    fn dev(&self) -> u64 {
        0
    }
    fn ino(&self) -> u64 {
        0
    }
    fn nlink(&self) -> u64 {
        1
    }
    fn blocks(&self) -> u64 {
        self.len().div_ceil(512)
    }
    fn mtime(&self) -> i64 {
        self.modified().map(crate::util::system_time_secs).unwrap_or(0)
    }
    fn mtime_nsec(&self) -> i64 {
        self.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.subsec_nanos() as i64)
    }
}

/// `std::os::unix::ffi::OsStrExt`, for paths git prints (UTF-8 on Windows).
pub trait OsStrExt {
    fn from_bytes(b: &[u8]) -> &Self;
    fn as_bytes(&self) -> &[u8];
}

impl OsStrExt for OsStr {
    fn from_bytes(b: &[u8]) -> &OsStr {
        // Not UTF-8: a name no file has, never an empty path (that would join to its parent).
        std::str::from_utf8(b).map_or(OsStr::new("\u{FFFD}"), OsStr::new)
    }
    fn as_bytes(&self) -> &[u8] {
        self.as_encoded_bytes()
    }
}

type Handle = *mut std::ffi::c_void;

extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
    fn GetExitCodeProcess(process: Handle, code: *mut u32) -> i32;
    fn CloseHandle(h: Handle) -> i32;
    fn GetLastError() -> u32;
    fn GetDiskFreeSpaceExW(dir: *const u16, free_to_caller: *mut u64, total: *mut u64, total_free: *mut u64) -> i32;
}

/// Size and free space of the volume `path` is on.
pub fn disk_info(path: &Path) -> crate::model::DiskInfo {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let (mut free, mut total, mut total_free) = (0u64, 0u64, 0u64);
    // SAFETY: a NUL-terminated wide string and three out-pointers to locals.
    if unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, &mut total, &mut total_free) } == 0 {
        return Default::default();
    }
    crate::model::DiskInfo { total, free, used: total.saturating_sub(free) }
}

/// Whether process `pid` is running. A process poo may not open (another user's, a protected
/// one) counts as running: only "no such process" says it is gone.
pub fn pid_alive(pid: u32) -> bool {
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const ERROR_INVALID_PARAMETER: u32 = 87;
    const STILL_ACTIVE: u32 = 259;
    if pid == 0 {
        return false;
    }
    // SAFETY: plain Win32 calls; the handle is closed before returning.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return GetLastError() != ERROR_INVALID_PARAMETER;
        }
        let mut code = 0u32;
        let ok = GetExitCodeProcess(h, &mut code);
        CloseHandle(h);
        ok == 0 || code == STILL_ACTIVE
    }
}

extern "C" {
    fn _localtime64_s(tm: *mut libc::tm, t: *const i64) -> i32;
    fn _mktime64(tm: *mut libc::tm) -> i64;
}

/// `localtime_r`: the local calendar time of unix time `t`.
pub fn localtime(t: i64) -> libc::tm {
    // SAFETY: the CRT fills the zeroed struct it is given.
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        _localtime64_s(&mut tm, &t);
        tm
    }
}

/// `mktime`: unix time of a local calendar time, normalizing out-of-range fields.
pub fn mktime(tm: &mut libc::tm) -> i64 {
    // SAFETY: the CRT reads and normalizes the struct it is given.
    unsafe { _mktime64(tm) }
}

/// Starts a child without a console window of its own and out of the parent's Ctrl-C group:
/// the closest Windows has to `setsid` for a detached helper.
pub fn detach(cmd: &mut std::process::Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    cmd.creation_flags(CREATE_NEW_PROCESS_GROUP | DETACHED_PROCESS);
}

/// Whether `p` is on a drive or share other than the one the home folder is on.
pub fn other_volume(p: &Path, home: &Path) -> bool {
    let root = |x: &Path| x.components().next().map(|c| c.as_os_str().to_string_lossy().to_lowercase());
    root(p) != root(home)
}
