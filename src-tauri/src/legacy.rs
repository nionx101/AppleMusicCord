//! Clean-up of the Python-based 1.x install (Windows only). It lived in
//! %LOCALAPPDATA%\AppleMusicCord, the same folder the 2.x installer uses, so
//! only its leftovers are removed, never anything that belongs to 2.x.

use std::path::PathBuf;

#[cfg(windows)]
fn install_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("AppleMusicCord"))
}

#[cfg(windows)]
fn data_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("AppleMusicCord.data"))
}

/// True when files from the 1.x installer are still around.
#[cfg(windows)]
pub fn detect() -> bool {
    let Some(dir) = install_dir() else { return false };
    dir.join("_internal").is_dir()
        || dir.join("unins000.exe").is_file()
        || dir.join("app.pid").is_file()
        || data_dir().is_some_and(|d| d.is_dir())
}

#[cfg(not(windows))]
pub fn detect() -> bool {
    false
}

/// Stop the 1.x tracker (if running), delete its files, registry entries and
/// the Inno Setup uninstall record. Idempotent.
#[cfg(windows)]
pub fn remove() -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_ALL_ACCESS};
    use winreg::RegKey;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let dir = install_dir().ok_or("LOCALAPPDATA is not set")?;
    let me = std::env::current_exe().map_err(|e| e.to_string())?;

    // Any other AppleMusicCord.exe is the old tracker; ours is excluded by pid.
    let _ = std::process::Command::new("taskkill")
        .args(["/F", "/IM", "AppleMusicCord.exe", "/FI", &format!("PID ne {}", std::process::id())])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    std::thread::sleep(std::time::Duration::from_millis(400));

    let mut removed = 0usize;
    for name in ["_internal", "app.pid", "config.json", "unins000.exe", "unins000.dat", "unins000.msg"] {
        let path = dir.join(name);
        let ok = if path.is_dir() {
            std::fs::remove_dir_all(&path).is_ok()
        } else if path.is_file() {
            std::fs::remove_file(&path).is_ok()
        } else {
            false
        };
        if ok {
            removed += 1;
        }
    }
    // The 1.x exe itself, unless 2.x now lives at that exact path.
    let old_exe = dir.join("AppleMusicCord.exe");
    let same = old_exe
        .canonicalize()
        .ok()
        .zip(me.canonicalize().ok())
        .is_some_and(|(a, b)| a == b);
    if old_exe.is_file() && !same && std::fs::remove_file(&old_exe).is_ok() {
        removed += 1;
    }
    if let Some(data) = data_dir() {
        if data.is_dir() && std::fs::remove_dir_all(&data).is_ok() {
            removed += 1;
        }
    }

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok(uninstall) = hkcu.open_subkey_with_flags(
        r"Software\Microsoft\Windows\CurrentVersion\Uninstall",
        KEY_ALL_ACCESS,
    ) {
        let _ = uninstall.delete_subkey_all("AppleMusicCord_is1");
    }
    // The 1.x autostart value always carried "--run"; 2.x uses "--minimized".
    if let Ok(run) = hkcu.open_subkey_with_flags(
        r"Software\Microsoft\Windows\CurrentVersion\Run",
        KEY_ALL_ACCESS,
    ) {
        if let Ok(value) = run.get_value::<String, _>("AppleMusicCord") {
            if value.contains("--run") {
                let _ = run.delete_value("AppleMusicCord");
            }
        }
    }

    Ok(format!("Removed the old version ({removed} items)."))
}

#[cfg(not(windows))]
pub fn remove() -> Result<String, String> {
    Ok("Nothing to remove on this platform.".into())
}
