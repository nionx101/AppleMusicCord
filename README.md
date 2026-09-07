<div align="center">

<img src="applemusiccordbanner.png" width="640" alt="AppleMusicCord">

**Show Apple Music on Discord like Spotify**

[![Release](https://img.shields.io/github/v/release/nionx101/AppleMusicCord?label=release&color=fc012f)](../../releases)
[![Build](https://img.shields.io/github/actions/workflow/status/nionx101/AppleMusicCord/release.yml?label=build)](../../actions)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-lightgrey)](#installation)
[![Built with Rust](https://img.shields.io/badge/built%20with-Rust%20%2B%20Tauri%202-24C8DB?logo=rust&logoColor=white)](https://tauri.app)

Song title, artist, album art, live progress bar and clickable Apple Music links,
rendered as a native Discord "Listening to Apple Music" status.

<br>

<img src="preview_img4.png" width="440" alt="Full activity card">

<br><br>

<img src="preview_img1.png" width="300" alt="Profile activity card">
&nbsp;
<img src="preview_img2.png" width="300" alt="User panel status">

<br>

<img src="preview_img3.png" width="230" alt="Member list status">

<sub>Your track shown in the activity card, your profile, the user panel and the member list.</sub>

</div>

---

## Features

| | |
|---|---|
| **Spotify style status** | "Listening to Apple Music" with song, artist and album artwork, nothing else on the card |
| **Live progress bar** | Follows skips instantly and seeks within 10 seconds, and the status disappears while paused |
| **Member list artist** | Friends see the artist next to your name, like Spotify |
| **Clickable everything** | Song, artist and artwork open the matching Apple Music page |
| **Search button** | One click for friends to find the track |
| **Tray only, no window** | One small native process. Two tick boxes in the tray menu, nothing else to learn |
| **Truly idle** | Sleeps at 0% CPU until Windows reports a media change, no polling, no browser engine |
| **Follows Discord** | Connects the moment Discord opens, goes quiet when it closes |
| **One codebase, three platforms** | Rust + Tauri 2, installers for Windows, macOS and Linux |

## Installation

Grab the file for your system from the [Releases](../../releases) page.

### Windows

1. Download `AppleMusicCord_2.0_x64-setup.exe` and run it. It installs for your user only, no admin prompt.
2. A small ♪ icon appears in the tray (next to the clock). Right click it for the menu.

It starts with Windows by default. Untick **Start with system** in the menu to change that.
If you still have the old 1.x Python version installed, the menu offers **Remove old version 1 files**.

Uninstall from **Settings > Apps > AppleMusicCord**.

### macOS

1. Download `AppleMusicCord_2.0_universal.dmg`, open it and drag AppleMusicCord to Applications.
2. The build is not notarised, so the first launch needs a right click > **Open**, or run once:

   ```bash
   xattr -cr /Applications/AppleMusicCord.app
   ```

3. Allow AppleMusicCord to control the Music app when macOS asks. It lives in the menu bar, there is no dock icon.

### Linux

Reads the player through MPRIS, so it works with [Cider](https://cider.sh) or any MPRIS-aware player. Needs `playerctl` and a tray (GNOME needs an AppIndicator extension).

```bash
sudo apt install playerctl        # or your distro's equivalent
chmod +x AppleMusicCord_2.0_amd64.AppImage
./AppleMusicCord_2.0_amd64.AppImage
```

A `.deb` is also provided and pulls `playerctl` in automatically.

## The tray menu

| Item | What it does |
|---|---|
| *Song* / *Artist* | What is playing right now, on two lines. Click either to open Apple Music |
| **Show on Discord** | Master switch for the status |
| **Start with system** | Launch quietly at login |
| **Remove old version 1 files…** | Only shown when the Python 1.x install is detected |
| **Quit** | Clears the status and exits |

**Files:** the log is `%LOCALAPPDATA%\com.nionx101.applemusiccord\logs\applemusiccord.log` and the settings
are `%APPDATA%\com.nionx101.applemusiccord\settings.json` (macOS and Linux use the usual app-support folders).

**Advanced:** to use your own Discord application (a custom name instead of "Apple Music"), put its id
in `settings.json` as `"clientId": "123..."` and restart. Leave it empty for the shared app.

## How it works

The Rust core reads the system media session, the same data your volume overlay shows,
and sends it to the Discord desktop app over the local Rich Presence socket.
Album art and links come from the public iTunes Search API, looked up once per song and cached.

On Windows the app is event driven: it registers for track and play-state events and sleeps
until the OS wakes it. Apple Music's timeline ticks (several per second) are deliberately not
subscribed, because just receiving them costs CPU; a seek inside a song is picked up by one
cheap check every 10 seconds instead. Discord is detected by opening its socket rather than
scanning the process list. There is no window and no WebView, only the native tray process.

It never touches Discord's own files, never asks for your Apple or Discord login and sends nothing
to any third party. Because it talks to Discord the official way, it survives every Discord update
and does not break the terms of service like client mods do.

## Building from source

Every release is built by [GitHub Actions](../../actions) on clean Windows, macOS and Linux machines.
To build locally you need [Node.js](https://nodejs.org) 20+ (only for the Tauri CLI), [Rust](https://rustup.rs) stable
and the [Tauri prerequisites](https://tauri.app/start/prerequisites/) for your platform.

```bash
git clone https://github.com/nionx101/AppleMusicCord.git
cd AppleMusicCord
npm install
npm run build
```

Installers land in `src-tauri/target/release/bundle/`, named `AppleMusicCord_2.0_x64-setup.exe` and so on.

Settings and log locations are listed under [The tray menu](#the-tray-menu).

## Troubleshooting

| Problem | Fix |
|---|---|
| No status appears | Make sure the Discord **desktop** app is running, then check Discord Settings > Activity Privacy > **Share your detected activity** |
| Status appears twice | The old 1.x tracker is still running. Use **Remove old version 1 files** in the tray menu |
| Status appears but no artwork | The song was not found in the Apple catalog, artwork falls back to the Apple Music logo |
| Buttons not clickable on my own profile | Discord hides presence buttons from yourself, other people see and can use them |
| No icon in the tray | Windows may have hidden it: click the ^ arrow near the clock, or drag it out. On GNOME install an AppIndicator extension |
| Something crashed | [Open an issue](../../issues) with the last lines of `applemusiccord.log` (path above) |

## Legacy 1.x (Python)

The original single-file Python version is kept in the repository (`applemusiccord.py`, `build_exe.bat`)
for reference and is no longer developed. Its installers are on the v1.0 release.

## Contributing

Issues and pull requests are welcome. If you found a bug, include your log and your OS version.

## Credits

- [AMWin-RP](https://github.com/PKBeam/AMWin-RP) for the public "Apple Music" Discord application
- [Tauri](https://tauri.app) for the tray, autostart and installers
- Apple's iTunes Search API for artwork and links

## License

Released under the [MIT License](LICENSE). You are free to copy and modify this project as long as the copyright notice stays in place.

<div align="center">
Made by <a href="https://github.com/nionx101">nionx101</a>
</div>
