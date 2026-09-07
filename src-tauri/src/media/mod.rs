//! Platform now-playing sources behind one small trait.
//!
//! Windows is fully event driven (the OS media session wakes us up), so the
//! worker sleeps at 0% CPU. macOS and Linux have no such public API without
//! private frameworks, so they read the player only while Discord is running.

use serde::Serialize;
use std::sync::mpsc::Sender;

use crate::presence::Event;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub playing: bool,
    /// Seconds into the track at the moment of reading.
    pub position: f64,
    /// Track length in seconds, 0 when unknown.
    pub duration: f64,
}

pub trait MediaSource: Send {
    /// True when the source wakes the worker itself; false means poll.
    fn is_event_driven(&self) -> bool;
    fn read(&mut self) -> Option<NowPlaying>;
    /// Bring the music player to the front, starting it if needed.
    fn open_player(&self);
}

/// Apple Music from the Microsoft Store, used when no session is bound yet.
#[cfg(target_os = "windows")]
pub const APPLE_MUSIC_AUMID: &str = "AppleInc.AppleMusicWin_nzyj5cx40ttqa!App";

/// Bring the running player to the front, or launch it if it is not running.
/// Launching alone (`shell:AppsFolder`) does nothing visible for an app that
/// is already open, so a visible window is looked for first.
#[cfg(target_os = "windows")]
pub fn focus_or_launch(aumid: &str) {
    if focus_player_window() {
        return;
    }
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let target = format!("shell:AppsFolder\\{aumid}");
    if let Err(e) = std::process::Command::new("explorer.exe")
        .arg(&target)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
    {
        crate::log::log(format!("Could not open Apple Music: {e}"));
    }
}

/// Find the visible top-level window of AppleMusic.exe or iTunes.exe,
/// restore it if minimised and make it the foreground window.
#[cfg(target_os = "windows")]
fn focus_player_window() -> bool {
    use ::windows::core::{BOOL, PWSTR};
    use ::windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
    use ::windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use ::windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextLengthW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
        SetForegroundWindow, ShowWindow, SW_RESTORE,
    };

    unsafe extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // Safety: lparam is the address of the `found` local below, valid for
        // the whole EnumWindows call.
        let found = unsafe { &mut *(lparam.0 as *mut Option<HWND>) };
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() || unsafe { GetWindowTextLengthW(hwnd) } == 0 {
            return true.into();
        }
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid == 0 {
            return true.into();
        }
        let Ok(process) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else {
            return true.into();
        };
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = unsafe {
            QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok()
        };
        let _ = unsafe { CloseHandle(process) };
        if !ok {
            return true.into();
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]).to_lowercase();
        let exe = path.rsplit('\\').next().unwrap_or("");
        if exe == "applemusic.exe" || exe == "itunes.exe" {
            *found = Some(hwnd);
            return false.into();
        }
        true.into()
    }

    let mut found: Option<HWND> = None;
    // Safety: `visit` only dereferences lparam as the pointer passed here.
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM(&mut found as *mut Option<HWND> as isize));
    }
    let Some(hwnd) = found else { return false };
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        SetForegroundWindow(hwnd).as_bool()
    }
}

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "linux")]
mod linux;

#[cfg(target_os = "windows")]
pub fn create(wake: Sender<Event>) -> Box<dyn MediaSource> {
    match windows::WindowsMedia::new(wake) {
        Ok(source) => Box::new(source),
        Err(e) => {
            crate::log::log(format!("Media session unavailable: {e}"));
            Box::new(Nothing)
        }
    }
}

#[cfg(target_os = "macos")]
pub fn create(_wake: Sender<Event>) -> Box<dyn MediaSource> {
    Box::new(macos::MacMedia)
}

#[cfg(target_os = "linux")]
pub fn create(_wake: Sender<Event>) -> Box<dyn MediaSource> {
    Box::new(linux::LinuxMedia)
}

/// Fallback when the platform API cannot be reached at all.
struct Nothing;

impl MediaSource for Nothing {
    fn is_event_driven(&self) -> bool {
        true
    }
    fn read(&mut self) -> Option<NowPlaying> {
        None
    }
    fn open_player(&self) {
        #[cfg(target_os = "windows")]
        focus_or_launch(APPLE_MUSIC_AUMID);
    }
}

/// Normalise raw player fields into (title, artist, album).
///
/// Apple Music on Windows reports "Artist — Album" in the artist field and
/// shows placeholders like "Connecting…" with no artist while loading.
pub fn clean(title: &str, artist_raw: &str, album_raw: &str) -> Option<(String, String, String)> {
    let title = title.trim();
    if title.is_empty() {
        return None;
    }
    let (mut artist, mut album) = split_artist_album(artist_raw);
    if !album_raw.trim().is_empty() {
        album = album_raw.trim().to_string();
    }
    if artist.is_empty() && (title.ends_with('…') || title.ends_with("...")) {
        return None;
    }
    for suffix in [" - Single", " - EP"] {
        if let Some(stripped) = album.strip_suffix(suffix) {
            album = stripped.trim().to_string();
        }
    }
    if album == title {
        album.clear();
    }
    if artist.is_empty() {
        artist = "Unknown artist".to_string();
    }
    Some((title.to_string(), artist, album))
}

fn split_artist_album(raw: &str) -> (String, String) {
    let mut parts = raw.splitn(2, " — ");
    let artist = parts.next().unwrap_or("").trim().to_string();
    let album = parts.next().unwrap_or("").trim().to_string();
    (artist, album)
}
