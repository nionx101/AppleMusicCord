# AppleMusicCord v2.0

A complete rewrite. Same idea, new engine: Rust + Tauri 2 instead of Python.

## What changed

- **Zero idle cost.** The tracker no longer polls. On Windows it sleeps until the system media session reports a track or play-state change, checks the position once every 10 seconds while a song plays, and detects Discord by opening its socket instead of scanning the process list every two seconds. Task Manager reads 0%.
- **Tray only.** No window, no browser engine, no WebView2 requirement. One small native process with a menu.
- **Settings in the tray menu.** Show on Discord and Start with system, that is all. Pausing always hides the status.
- **Cleaner card.** Song title and artist only, no third row.
- **Placeholder filter.** Apple Music's "Connecting…" loading title is no longer sent to Discord.
- **Installers for every platform** from one codebase: NSIS and MSI for Windows, a universal `.dmg` for macOS, AppImage and `.deb` for Linux.
- **One-click clean-up of 1.x.** If the old Python version is still installed, the tray menu removes it.

## Install

- **Windows:** run `AppleMusicCord_2.0_x64-setup.exe`. Per-user install, no admin prompt. SmartScreen may warn because the file is new and unsigned: click "More info", then "Run anyway".
- **macOS:** open the `.dmg`, drag to Applications, right click > Open the first time.
- **Linux:** `chmod +x` the AppImage and run it, or install the `.deb`. Needs `playerctl`.

## Requirements

- Discord desktop app
- Windows 10/11 with the Apple Music app, macOS 10.15+ with the Music app, or Linux with an MPRIS player such as Cider

## Notes

- macOS and Linux read the player only while Discord is running, every couple of seconds. Event-driven reading on those platforms is planned.
- A custom Discord application id can be set in `settings.json` (open it from the tray menu).
- The 1.x Python source stays in the repository for reference.
