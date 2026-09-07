//! The worker thread: waits for media events, keeps one Discord connection and
//! sends an update only when something the viewer can see has changed.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};
use tauri::menu::{CheckMenuItem, Menu, MenuItem};
use tauri::tray::TrayIcon;
use tauri::{AppHandle, Wry};

use crate::config::Settings;
use crate::discord::Discord;
use crate::itunes::{ItunesClient, Lookup};
use crate::log::log;
use crate::media::{self, NowPlaying};
use crate::menu_text;

/// Seconds of drift before a seek is reported to Discord.
const SEEK_TOLERANCE: i64 = 3;
const RECONNECT_EVERY: Duration = Duration::from_secs(15);
/// Retry cadence after Discord actively refused the handshake.
const RECONNECT_BACKOFF: Duration = Duration::from_secs(60);
/// Discord's limits for activity text and button URLs.
const MAX_TEXT_CHARS: usize = 128;
const MAX_URL_CHARS: usize = 512;
const POLL_PLAYING: Duration = Duration::from_secs(2);
const POLL_IDLE: Duration = Duration::from_secs(4);
/// Event-driven platforms re-check the position this often while a song plays.
/// Track changes and pause/play arrive as events; this only catches seeks.
const RESYNC_PLAYING: Duration = Duration::from_secs(10);
const RESYNC_IDLE: Duration = Duration::from_secs(600);

#[derive(Debug)]
pub enum Event {
    /// Something in the media session changed.
    Media,
    /// Settings were saved from the tray menu.
    SettingsChanged,
    /// The song or artist line in the tray menu was clicked.
    OpenPlayer,
    /// Clear the status and exit.
    Quit,
}

/// Longest menu line before it is cut with an ellipsis, so a long title
/// cannot stretch the whole menu.
const MENU_LINE_CHARS: usize = 32;

pub fn shorten(s: &str) -> String {
    let mut chars = s.chars();
    let head: String = chars.by_ref().take(MENU_LINE_CHARS).collect();
    if chars.next().is_some() {
        let trimmed = head.trim_end();
        let keep: String = trimmed.chars().take(MENU_LINE_CHARS - 1).collect();
        format!("{}…", keep.trim_end())
    } else {
        head
    }
}

/// Handles to the tray pieces the worker updates. Cloned out of the shared
/// mutex before use, because menu calls hop to the main thread and wait.
#[derive(Clone)]
pub struct TrayHandles {
    pub icon: TrayIcon<Wry>,
    pub menu: Menu<Wry>,
    pub title_item: MenuItem<Wry>,
    pub artist_item: MenuItem<Wry>,
    pub enabled_item: CheckMenuItem<Wry>,
    pub autostart_item: CheckMenuItem<Wry>,
    pub legacy_item: MenuItem<Wry>,
}

/// State shared between the worker and the tray menu.
pub struct Shared {
    pub settings: Mutex<Settings>,
    pub tray: Mutex<Option<TrayHandles>>,
}

impl Shared {
    pub fn new(settings: Settings) -> Self {
        Self {
            settings: Mutex::new(settings),
            tray: Mutex::new(None),
        }
    }

    pub fn settings(&self) -> Settings {
        self.settings.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn tray(&self) -> Option<TrayHandles> {
        self.tray.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

struct Sent {
    title: String,
    artist: String,
    end_ts: i64,
}

pub fn spawn(app: AppHandle, shared: Arc<Shared>, tx: Sender<Event>, rx: Receiver<Event>) {
    std::thread::Builder::new()
        .name("presence".into())
        .spawn(move || run(app, shared, tx, rx))
        .expect("spawn presence worker");
}

fn run(app: AppHandle, shared: Arc<Shared>, tx: Sender<Event>, rx: Receiver<Event>) {
    let mut media = media::create(tx.clone());
    let mut itunes = ItunesClient::new();
    let mut discord: Option<Discord> = None;
    let mut sent: Option<Sent> = None;
    let mut next_connect = Instant::now();
    let mut last_connect_error: Option<String> = None;
    let mut client_id = shared.settings().effective_client_id().to_string();
    let mut tray_label: Option<String> = None;
    log(format!(
        "Tracker started ({} media source), waiting for Discord.",
        if media.is_event_driven() { "event-driven" } else { "polling" }
    ));

    loop {
        // Discord connection ------------------------------------------------
        if discord.as_ref().is_some_and(|d| !d.check_alive()) {
            discord = None;
            sent = None;
            next_connect = Instant::now();
            log("Discord closed, sleeping until it comes back.");
        }
        if discord.is_none() && Instant::now() >= next_connect {
            match Discord::connect(&client_id) {
                Ok(d) => {
                    discord = Some(d);
                    last_connect_error = None;
                    log("Connected to Discord.");
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    // Discord is simply not running.
                    next_connect = Instant::now() + RECONNECT_EVERY;
                }
                Err(e) => {
                    // Discord is there but refused us (bad client id, mid-update):
                    // say so once and back off, instead of a log line every 15 s.
                    let msg = e.to_string();
                    if last_connect_error.as_deref() != Some(msg.as_str()) {
                        log(format!("Discord connection failed: {msg}"));
                        last_connect_error = Some(msg);
                    }
                    next_connect = Instant::now() + RECONNECT_BACKOFF;
                }
            }
        }

        // Media ---------------------------------------------------------------
        let settings = shared.settings();
        let track = if discord.is_some() || media.is_event_driven() {
            media.read()
        } else {
            None
        };
        // Paused always hides the status, like Spotify does.
        let visible = track.as_ref().filter(|t| settings.presence_enabled && t.playing);

        // Sync with Discord --------------------------------------------------
        let mut retry_now = false;
        if let Some(d) = discord.as_ref() {
            match visible {
                Some(t) => {
                    let end_ts = unix_now() - t.position as i64 + t.duration as i64;
                    let changed_song = sent
                        .as_ref()
                        .is_none_or(|s| s.title != t.title || s.artist != t.artist);
                    // Re-send on a new song or a seek.
                    let needs_update = changed_song
                        || sent.as_ref().is_some_and(|s| (s.end_ts - end_ts).abs() > SEEK_TOLERANCE);
                    if needs_update {
                        let info = itunes.lookup(&t.artist, &t.title);
                        let activity = build_activity(t, &info);
                        match d.set_activity(Some(activity)) {
                            Ok(()) => {
                                if changed_song {
                                    log(format!("Now playing: {} - {}", t.title, t.artist));
                                }
                                sent = Some(Sent {
                                    title: t.title.clone(),
                                    artist: t.artist.clone(),
                                    end_ts,
                                });
                            }
                            Err(e) => {
                                log(format!("Sending status failed: {e}"));
                                if d.check_alive() {
                                    // Discord rejected this exact payload: remember it
                                    // so it is not retried until the song changes.
                                    sent = Some(Sent {
                                        title: t.title.clone(),
                                        artist: t.artist.clone(),
                                        end_ts,
                                    });
                                } else {
                                    retry_now = true;
                                }
                            }
                        }
                    }
                }
                None => {
                    if sent.is_some() {
                        match d.set_activity(None) {
                            Ok(()) => log("Nothing playing, status cleared."),
                            Err(e) => log(format!("Clearing status failed: {e}")),
                        }
                        sent = None;
                    }
                }
            }
        }

        // Tray ------------------------------------------------------------------
        update_tray(&shared, track.as_ref(), discord.is_some(), &mut tray_label);

        // Sleep until something happens -------------------------------------
        if retry_now {
            // Discord went away mid-update: reconnect and resend right away.
            continue;
        }
        let playing = track.as_ref().is_some_and(|t| t.playing);
        let timeout = if discord.is_none() {
            if media.is_event_driven() && !playing {
                // Nothing to show anyway: a song starting wakes us up, and the
                // connection attempt happens then.
                RESYNC_IDLE
            } else {
                next_connect.saturating_duration_since(Instant::now()).max(Duration::from_secs(1))
            }
        } else if media.is_event_driven() {
            if playing { RESYNC_PLAYING } else { RESYNC_IDLE }
        } else if track.is_some() {
            POLL_PLAYING
        } else {
            POLL_IDLE
        };
        let mut quit = false;
        let mut events = Vec::new();
        match rx.recv_timeout(timeout) {
            Ok(ev) => events.push(ev),
            Err(RecvTimeoutError::Disconnected) => quit = true,
            Err(RecvTimeoutError::Timeout) => {}
        }
        // Coalesce bursts of events into one pass.
        while let Ok(ev) = rx.try_recv() {
            events.push(ev);
        }
        for ev in events {
            match ev {
                Event::Quit => quit = true,
                Event::OpenPlayer => media.open_player(),
                Event::SettingsChanged => {
                    let new_id = shared.settings().effective_client_id().to_string();
                    if new_id != client_id {
                        client_id = new_id;
                        discord = None;
                        sent = None;
                        next_connect = Instant::now();
                    }
                }
                Event::Media => {}
            }
        }
        if quit {
            break;
        }
    }

    if let (Some(d), true) = (discord.as_ref(), sent.is_some()) {
        let _ = d.set_activity(None);
    }
    log("Tracker stopped.");
    app.exit(0);
}

/// Discord rejects text shorter than 2 or longer than 128 characters.
fn clamp_text(s: &str) -> String {
    let mut out: String = s.chars().take(MAX_TEXT_CHARS).collect();
    if out.chars().count() < 2 {
        out.push('\u{200B}');
    }
    out
}

/// Discord rejects URLs longer than 512 characters; fall back to the plain site.
fn clamp_url(url: &str) -> &str {
    if url.chars().count() <= MAX_URL_CHARS {
        url
    } else {
        "https://music.apple.com/"
    }
}

fn build_activity(t: &NowPlaying, info: &Lookup) -> Value {
    // No large_text on purpose: Discord renders it as a third row under the
    // artist for Listening activities, and the card should stay song + artist.
    let song_url = clamp_url(&info.song_url);
    let assets = json!({
        "large_image": info.artwork.as_deref().unwrap_or("applemusic1024x"),
        "large_url": song_url,
    });
    let mut activity = json!({
        "type": 2,                   // Listening
        "status_display_type": 1,    // member list shows the artist, like Spotify
        "details": clamp_text(&t.title),
        "details_url": song_url,
        "state": clamp_text(&t.artist),
        "state_url": clamp_url(&info.artist_url),
        "assets": assets,
        "buttons": [{ "label": "Search on Apple Music", "url": clamp_url(&info.search_url) }],
    });
    if t.duration > 0.0 {
        let start = unix_now() - t.position as i64;
        activity["timestamps"] = json!({ "start": start, "end": start + t.duration as i64 });
    }
    activity
}

/// The tray shows the song on one line and the artist under it, like the
/// Discord card. It only cares about song, artist and play state.
fn update_tray(shared: &Shared, track: Option<&NowPlaying>, connected: bool, last: &mut Option<String>) {
    let (title, artist) = match track {
        Some(t) if t.playing => (t.title.clone(), t.artist.clone()),
        Some(t) => (t.title.clone(), format!("{} (paused)", t.artist)),
        None if connected => ("Nothing playing".to_string(), "Open Apple Music".to_string()),
        None => ("Waiting for Discord".to_string(), "Open Apple Music".to_string()),
    };
    let key = format!("{title}\n{artist}");
    if last.as_deref() == Some(key.as_str()) {
        return;
    }
    *last = Some(key.clone());
    if let Some(tray) = shared.tray() {
        let _ = tray.title_item.set_text(menu_text(&shorten(&title)));
        let _ = tray.artist_item.set_text(menu_text(&shorten(&artist)));
        let _ = tray.icon.set_tooltip(Some(key));
    }
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
