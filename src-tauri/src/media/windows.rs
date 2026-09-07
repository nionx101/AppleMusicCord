//! Windows: Global System Media Transport Controls (the data the volume
//! overlay shows). Event driven, no polling.
//!
//! Only track and play-state events are subscribed. Apple Music raises a
//! timeline event several times a second while playing, and merely receiving
//! those costs CPU, so seeks are instead picked up by the worker's slow
//! re-check while a song plays.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use windows::core::Result as WinResult;
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
    GlobalSystemMediaTransportControlsSessionTimelineProperties as Timeline,
};
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

use super::{clean, focus_or_launch, MediaSource, NowPlaying, APPLE_MUSIC_AUMID};
use crate::presence::Event;

/// 100ns ticks between 1601-01-01 (FILETIME epoch) and 1970-01-01.
const FILETIME_UNIX_OFFSET: i64 = 116_444_736_000_000_000;

pub struct WindowsMedia {
    manager: Manager,
    bound: Option<Bound>,
    sessions_dirty: Arc<AtomicBool>,
    /// Whether the previous read saw the track playing.
    was_playing: bool,
    /// Last successful read, returned again when a read fails transiently.
    last_ok: Option<NowPlaying>,
    wake: Sender<Event>,
    _manager_token: i64,
}

/// The Apple Music session with its event registrations; dropping unregisters.
struct Bound {
    session: Session,
    /// App user model id of the player, used to bring it to the front.
    aumid: String,
    tokens: [i64; 2],
}

impl Drop for Bound {
    fn drop(&mut self) {
        let _ = self.session.RemoveMediaPropertiesChanged(self.tokens[0]);
        let _ = self.session.RemovePlaybackInfoChanged(self.tokens[1]);
    }
}

impl WindowsMedia {
    pub fn new(wake: Sender<Event>) -> WinResult<Self> {
        // Join the multithreaded apartment; harmless if already initialised.
        unsafe {
            let _ = RoInitialize(RO_INIT_MULTITHREADED);
        }
        let manager = Manager::RequestAsync()?.join()?;
        let sessions_dirty = Arc::new(AtomicBool::new(true));
        let token = {
            let dirty = sessions_dirty.clone();
            let wake = wake.clone();
            manager.SessionsChanged(&TypedEventHandler::new(move |_, _| {
                dirty.store(true, Ordering::SeqCst);
                let _ = wake.send(Event::Media);
                Ok(())
            }))?
        };
        Ok(Self {
            manager,
            bound: None,
            sessions_dirty,
            was_playing: false,
            last_ok: None,
            wake,
            _manager_token: token,
        })
    }

    fn rebind(&mut self) {
        self.bound = None;
        let Ok(sessions) = self.manager.GetSessions() else { return };
        for session in sessions {
            let aumid = session
                .SourceAppUserModelId()
                .map(|h| h.to_string())
                .unwrap_or_default();
            let id = aumid.to_lowercase();
            if !(id.contains("applemusic") || id.contains("itunes")) {
                continue;
            }
            match self.subscribe(&session) {
                Ok(tokens) => {
                    self.bound = Some(Bound { session, aumid, tokens });
                    return;
                }
                Err(e) => crate::log::log(format!("Could not subscribe to media session: {e}")),
            }
        }
    }

    fn subscribe(&self, session: &Session) -> WinResult<[i64; 2]> {
        let wake = self.wake.clone();
        let t0 = session.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
            let _ = wake.send(Event::Media);
            Ok(())
        }))?;
        let wake = self.wake.clone();
        let t1 = session.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
            let _ = wake.send(Event::Media);
            Ok(())
        }))?;
        Ok([t0, t1])
    }
}

impl MediaSource for WindowsMedia {
    fn is_event_driven(&self) -> bool {
        true
    }

    fn read(&mut self) -> Option<NowPlaying> {
        if self.sessions_dirty.swap(false, Ordering::SeqCst) {
            self.rebind();
        }
        let Some(bound) = self.bound.as_ref() else {
            self.was_playing = false;
            self.last_ok = None;
            return None;
        };
        // Right after a resume the play state flips before the timeline
        // snapshot is refreshed, so its age is only trusted mid-playback.
        let track = match read_session(&bound.session, self.was_playing) {
            Ok(track) => {
                self.last_ok = track.clone();
                track
            }
            Err(e) => {
                // Apple Music sometimes fails a read mid track-change. Keep the
                // last good answer (the 10 s re-check retries) and rebind next
                // time in case the session really went away.
                crate::log::log(format!("Media read failed, keeping last state: {e}"));
                self.sessions_dirty.store(true, Ordering::SeqCst);
                self.last_ok.clone()
            }
        };
        self.was_playing = track.as_ref().is_some_and(|t| t.playing);
        track
    }

    fn open_player(&self) {
        let aumid = self
            .bound
            .as_ref()
            .map(|b| b.aumid.as_str())
            .filter(|a| !a.is_empty())
            .unwrap_or(APPLE_MUSIC_AUMID);
        focus_or_launch(aumid);
    }
}

fn read_session(session: &Session, trust_snapshot_age: bool) -> WinResult<Option<NowPlaying>> {
    let status = session.GetPlaybackInfo()?.PlaybackStatus()?;
    let playing = status == PlaybackStatus::Playing;
    if !playing && status != PlaybackStatus::Paused {
        return Ok(None);
    }
    let props = session.TryGetMediaPropertiesAsync()?.join()?;
    let title = props.Title()?.to_string();
    let artist = props.Artist()?.to_string();
    let album = props.AlbumTitle()?.to_string();
    let Some((title, artist, album)) = clean(&title, &artist, &album) else {
        return Ok(None);
    };
    let (position, duration) =
        timeline_now(&session.GetTimelineProperties()?, playing, trust_snapshot_age);
    Ok(Some(NowPlaying {
        title,
        artist,
        album,
        playing,
        position,
        duration,
    }))
}

/// Current (position, duration) in seconds. The reported position is a
/// snapshot, so while playing the time since that snapshot is added. Apple
/// Music refreshes the snapshot several times a second during playback; an
/// old snapshot right after a resume is stale and is used as-is.
fn timeline_now(timeline: &Timeline, playing: bool, trust_snapshot_age: bool) -> (f64, f64) {
    let mut position = timeline.Position().map(|t| t.Duration).unwrap_or(0) as f64 / 1e7;
    let duration = timeline.EndTime().map(|t| t.Duration).unwrap_or(0) as f64 / 1e7;
    if playing {
        let updated = timeline.LastUpdatedTime().map(|t| t.UniversalTime).unwrap_or(0);
        if updated > 0 {
            let elapsed = (now_filetime() - updated) as f64 / 1e7;
            let limit = if trust_snapshot_age { 3600.0 } else { 2.0 };
            if elapsed > 0.0 && elapsed < limit {
                position += elapsed;
            }
        }
    }
    if duration > 0.0 && position > duration {
        position = duration;
    }
    (position, duration)
}

fn now_filetime() -> i64 {
    let unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as i64 / 100)
        .unwrap_or(0);
    unix + FILETIME_UNIX_OFFSET
}
