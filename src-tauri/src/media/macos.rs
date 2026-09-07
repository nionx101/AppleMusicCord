//! macOS: ask the Music app through AppleScript. Polled only while Discord is
//! connected, so nothing runs when there is nobody to show the status to.

use std::process::Command;

use super::{clean, MediaSource, NowPlaying};

const SEP: &str = "|~|";

const SCRIPT: &str = r#"
tell application "System Events"
    if not (exists process "Music") then return ""
end tell
tell application "Music"
    if player state is stopped then return ""
    set t to name of current track
    set a to artist of current track
    set al to album of current track
    set p to player position
    set d to duration of current track
    set s to (player state as string)
    return t & "|~|" & a & "|~|" & al & "|~|" & p & "|~|" & d & "|~|" & s
end tell
"#;

pub struct MacMedia;

impl MediaSource for MacMedia {
    fn is_event_driven(&self) -> bool {
        false
    }

    fn read(&mut self) -> Option<NowPlaying> {
        let output = Command::new("osascript").arg("-e").arg(SCRIPT).output().ok()?;
        let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let parts: Vec<&str> = text.split(SEP).collect();
        if parts.len() != 6 {
            return None;
        }
        let (title, artist, album) = clean(parts[0], parts[1], parts[2])?;
        let position = parts[3].trim().replace(',', ".").parse().unwrap_or(0.0);
        let duration = parts[4].trim().replace(',', ".").parse().unwrap_or(0.0);
        let playing = parts[5].trim().eq_ignore_ascii_case("playing");
        Some(NowPlaying {
            title,
            artist,
            album,
            playing,
            position,
            duration,
        })
    }

    fn open_player(&self) {
        if let Err(e) = Command::new("open").args(["-a", "Music"]).spawn() {
            crate::log::log(format!("Could not open Music: {e}"));
        }
    }
}
