//! Linux: MPRIS through playerctl, which works with Cider or any MPRIS player.
//! Polled only while Discord is connected.

use std::process::Command;

use super::{clean, MediaSource, NowPlaying};

const SEP: &str = "|~|";
const FORMAT: &str = "{{status}}|~|{{title}}|~|{{artist}}|~|{{album}}|~|{{mpris:length}}|~|{{position}}";

pub struct LinuxMedia;

fn run(args: &[&str]) -> Option<String> {
    let output = Command::new("playerctl").args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

impl MediaSource for LinuxMedia {
    fn is_event_driven(&self) -> bool {
        false
    }

    fn read(&mut self) -> Option<NowPlaying> {
        let players: Vec<String> = run(&["-l"])?
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(String::from)
            .collect();
        // Apple Music style players first, then anything else that is playing.
        let mut ordered: Vec<&String> = players
            .iter()
            .filter(|p| {
                let l = p.to_lowercase();
                l.contains("cider") || l.contains("apple") || l.contains("music")
            })
            .collect();
        ordered.extend(players.iter().filter(|p| !ordered.contains(p)));

        let mut paused: Option<NowPlaying> = None;
        for player in ordered {
            let Some(meta) = run(&["-p", player, "metadata", "--format", FORMAT]) else {
                continue;
            };
            let parts: Vec<&str> = meta.split(SEP).collect();
            if parts.len() < 6 {
                continue;
            }
            let playing = parts[0].trim() == "Playing";
            if !playing && parts[0].trim() != "Paused" {
                continue;
            }
            let Some((title, artist, album)) = clean(parts[1], parts[2], parts[3]) else {
                continue;
            };
            let duration = parts[4].trim().parse::<f64>().map(|us| us / 1e6).unwrap_or(0.0);
            let position = parts[5].trim().replace(',', ".").parse().unwrap_or(0.0);
            let track = NowPlaying {
                title,
                artist,
                album,
                playing,
                position,
                duration,
            };
            if playing {
                return Some(track);
            }
            paused.get_or_insert(track);
        }
        paused
    }

    /// Ask the first MPRIS player to raise its window (the MPRIS `Raise` call).
    fn open_player(&self) {
        let Some(list) = run(&["-l"]) else { return };
        let players: Vec<&str> = list.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        let preferred = players.iter().find(|p| {
            let l = p.to_lowercase();
            l.contains("cider") || l.contains("apple") || l.contains("music")
        });
        let Some(player) = preferred.or(players.first()) else { return };
        let dest = format!("--dest=org.mpris.MediaPlayer2.{player}");
        let result = Command::new("dbus-send")
            .args(["--session", &dest, "/org/mpris/MediaPlayer2", "org.mpris.MediaPlayer2.Raise"])
            .spawn();
        if let Err(e) = result {
            crate::log::log(format!("Could not raise the player: {e}"));
        }
    }
}
