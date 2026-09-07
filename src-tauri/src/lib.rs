//! AppleMusicCord 2: a tray app that mirrors Apple Music to Discord.
//!
//! There is no window at all. Everything is configured from the tray menu, so
//! the process is one small native binary and no browser engine ever starts.
//! All tracking runs on one worker thread that sleeps until the OS or Discord
//! wakes it.

mod config;
mod discord;
mod itunes;
mod legacy;
mod log;
mod media;
mod presence;

use std::sync::mpsc::{self, Sender};
use std::sync::Arc;

use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager, RunEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

use config::{ConfigStore, Settings};
use presence::{Event, Shared, TrayHandles};

const RELEASES_URL: &str = "https://github.com/nionx101/AppleMusicCord/releases";

/// Cargo and the installer formats need "2.0.0"; people see "2.0".
pub fn display_version() -> String {
    let full = env!("CARGO_PKG_VERSION");
    full.strip_suffix(".0").map(str::to_string).unwrap_or_else(|| full.to_string())
}

const ID_TITLE: &str = "title";
const ID_ARTIST: &str = "artist";
const ID_ENABLED: &str = "enabled";
const ID_AUTOSTART: &str = "autostart";
const ID_LEGACY: &str = "legacy";
const ID_ABOUT: &str = "about";
const ID_QUIT: &str = "quit";

pub struct AppState {
    shared: Arc<Shared>,
    tx: Sender<Event>,
    store: ConfigStore,
}

/// Windows treats a lone `&` in menu text as a mnemonic marker and eats it.
pub fn menu_text(s: &str) -> String {
    if cfg!(windows) {
        s.replace('&', "&&")
    } else {
        s.to_string()
    }
}

fn save_settings(app: &AppHandle, settings: Settings) {
    let state = app.state::<AppState>();
    if let Err(e) = state.store.save(&settings) {
        log::log(format!("Could not save settings: {e}"));
    }
    *state.shared.settings.lock().unwrap_or_else(|e| e.into_inner()) = settings;
    let _ = state.tx.send(Event::SettingsChanged);
}

/// Open a URL with the platform's default handler.
fn open_external(target: &str) {
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = std::process::Command::new("explorer");
        c.arg(target);
        c
    };
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = std::process::Command::new("open");
        c.arg(target);
        c
    };
    #[cfg(target_os = "linux")]
    let mut cmd = {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(target);
        c
    };
    if let Err(e) = cmd.spawn() {
        log::log(format!("Could not open {target}: {e}"));
    }
}

fn autostart_enabled(app: &AppHandle) -> bool {
    app.autolaunch().is_enabled().unwrap_or(false)
}

fn build_tray(app: &AppHandle, shared: &Shared) -> tauri::Result<()> {
    let settings = shared.settings();
    // Song on one line, artist under it; clicking either opens Apple Music.
    let title_item = MenuItem::with_id(app, ID_TITLE, "Waiting for Discord", true, None::<&str>)?;
    let artist_item = MenuItem::with_id(app, ID_ARTIST, "Open Apple Music", true, None::<&str>)?;
    let enabled_item = CheckMenuItem::with_id(
        app,
        ID_ENABLED,
        "Show on Discord",
        true,
        settings.presence_enabled,
        None::<&str>,
    )?;
    let autostart_item = CheckMenuItem::with_id(
        app,
        ID_AUTOSTART,
        "Start with system",
        true,
        autostart_enabled(app),
        None::<&str>,
    )?;
    let legacy_item = MenuItem::with_id(
        app,
        ID_LEGACY,
        "Remove old version 1 files…",
        true,
        None::<&str>,
    )?;
    let about_item = MenuItem::with_id(
        app,
        ID_ABOUT,
        format!("AppleMusicCord v{}", display_version()),
        true,
        None::<&str>,
    )?;
    let quit_item = MenuItem::with_id(app, ID_QUIT, "Quit", true, None::<&str>)?;

    let sep1 = PredefinedMenuItem::separator(app)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let sep3 = PredefinedMenuItem::separator(app)?;
    let mut items: Vec<&dyn tauri::menu::IsMenuItem<tauri::Wry>> =
        vec![&title_item, &artist_item, &sep1, &enabled_item, &autostart_item, &sep2];
    if legacy::detect() {
        items.push(&legacy_item);
        items.push(&sep3);
    }
    items.push(&about_item);
    items.push(&quit_item);
    let menu = Menu::with_items(app, &items)?;

    let icon = app
        .default_window_icon()
        .cloned()
        .ok_or_else(|| tauri::Error::AssetNotFound("app icon".into()))?;

    let tray = TrayIconBuilder::with_id("main")
        .icon(icon)
        .tooltip("AppleMusicCord")
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(|app, event| on_menu(app, event.id.as_ref()))
        .build(app)?;

    *shared.tray.lock().unwrap_or_else(|e| e.into_inner()) = Some(TrayHandles {
        icon: tray,
        menu,
        title_item,
        artist_item,
        enabled_item,
        autostart_item,
        legacy_item,
    });
    Ok(())
}

fn on_menu(app: &AppHandle, id: &str) {
    let state = app.state::<AppState>();
    let Some(tray) = state.shared.tray() else { return };
    let mut settings = state.shared.settings();
    match id {
        ID_TITLE | ID_ARTIST => {
            let _ = state.tx.send(Event::OpenPlayer);
        }
        ID_ENABLED => {
            settings.presence_enabled = !settings.presence_enabled;
            let _ = tray.enabled_item.set_checked(settings.presence_enabled);
            save_settings(app, settings);
        }
        ID_AUTOSTART => {
            let on = !autostart_enabled(app);
            let result = if on { app.autolaunch().enable() } else { app.autolaunch().disable() };
            if let Err(e) = result {
                log::log(format!("Autostart could not be changed: {e}"));
            }
            let now_on = autostart_enabled(app);
            let _ = tray.autostart_item.set_checked(now_on);
            settings.autostart = now_on;
            save_settings(app, settings);
        }
        ID_ABOUT => open_external(RELEASES_URL),
        ID_LEGACY => {
            let app = app.clone();
            // Dialogs block, so ask off the main thread.
            std::thread::spawn(move || {
                let yes = app
                    .dialog()
                    .message(
                        "Remove the old Python version 1 of AppleMusicCord?\n\n\
                         This stops its tracker, deletes its files and uninstall entry, \
                         and keeps version 2 exactly as it is.",
                    )
                    .title("AppleMusicCord")
                    .kind(MessageDialogKind::Warning)
                    .buttons(MessageDialogButtons::OkCancelCustom("Remove".into(), "Keep".into()))
                    .blocking_show();
                if !yes {
                    return;
                }
                let keep_autostart = autostart_enabled(&app);
                let outcome = legacy::remove();
                if keep_autostart {
                    // The 1.x uninstall record may have taken the shared autostart value.
                    let _ = app.autolaunch().enable();
                }
                let state = app.state::<AppState>();
                if let Some(tray) = state.shared.tray() {
                    let _ = tray.autostart_item.set_checked(autostart_enabled(&app));
                    if outcome.is_ok() {
                        // Gone for good: the item only ever exists while 1.x files do.
                        let _ = tray.menu.remove(&tray.legacy_item);
                    }
                }
                match outcome {
                    Ok(msg) => log::log(msg),
                    Err(e) => {
                        log::log(format!("Removing version 1 failed: {e}"));
                        notify(&app, &format!("Removing version 1 failed:\n{e}\n\nSee the log for details."));
                    }
                }
            });
        }
        ID_QUIT => {
            let _ = state.tx.send(Event::Quit);
            // The worker clears the status and exits. If it is stuck in a
            // pipe read because Discord stopped answering, leave anyway;
            // Discord drops the status itself when the pipe closes.
            let app = app.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(2));
                app.exit(0);
            });
        }
        _ => {}
    }
}

fn notify(app: &AppHandle, text: &str) {
    app.dialog()
        .message(text)
        .title("AppleMusicCord")
        .kind(MessageDialogKind::Info)
        .show(|_| {});
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let (tx, rx) = mpsc::channel::<Event>();
    let mut rx = Some(rx);

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            notify(app, "AppleMusicCord is already running.\nLook for its icon in the tray.");
        }))
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec!["--minimized"]),
        ))
        .plugin(tauri_plugin_dialog::init())
        .setup(move |app| {
            let handle = app.handle().clone();
            let paths = app.path();
            if let Ok(dir) = paths.app_log_dir() {
                log::init(&dir);
            }
            let config_dir = paths
                .app_config_dir()
                .unwrap_or_else(|_| std::env::temp_dir().join("AppleMusicCord"));
            let store = ConfigStore::new(config_dir);
            let mut settings = store.load();
            log::log(format!("AppleMusicCord v{} starting.", display_version()));

            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            let first_run = !settings.first_run_done;
            if first_run {
                settings.first_run_done = true;
                let _ = store.save(&settings);
            }
            // Re-apply the autostart wish every start: an uninstall/reinstall
            // or a Windows clean-up may have removed the registry entry.
            if settings.autostart && !autostart_enabled(&handle) {
                match handle.autolaunch().enable() {
                    Ok(()) => log::log("Autostart entry restored."),
                    Err(e) => log::log(format!("Autostart could not be enabled: {e}")),
                }
            }

            let shared = Arc::new(Shared::new(settings));
            if let Err(e) = build_tray(&handle, &shared) {
                log::log(format!("Tray icon failed: {e}"));
            }
            app.manage(AppState {
                shared: shared.clone(),
                tx: tx.clone(),
                store,
            });

            if let Some(rx) = rx.take() {
                presence::spawn(handle.clone(), shared, tx.clone(), rx);
            }

            if first_run {
                notify(
                    &handle,
                    "AppleMusicCord is running in the tray.\nRight-click its icon to change settings.",
                );
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building AppleMusicCord")
        .run(|_app, event| {
            // No windows exist, but never let a stray exit request end the tray app.
            if let RunEvent::ExitRequested { api, code, .. } = event {
                if code.is_none() {
                    api.prevent_exit();
                }
            }
        });
}
