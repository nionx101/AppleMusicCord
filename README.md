<div align="center">

<img src="applemusiccordbanner.png" width="640" alt="AppleMusicCord">

**Show Apple Music on Discord like Spotify**

[![Release](https://img.shields.io/github/v/release/nionx101/AppleMusicCord?label=release&color=fc012f)](../../releases)
[![Build](https://img.shields.io/github/actions/workflow/status/nionx101/AppleMusicCord/build.yml?label=build)](../../actions)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-lightgrey)](#building-from-source)
[![Python](https://img.shields.io/badge/python-3.10%2B-3776AB?logo=python&logoColor=white)](https://www.python.org/)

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
| **Spotify style status** | "Listening to Apple Music" with song, artist and album artwork |
| **Live progress bar** | Stays in sync when you pause, skip or seek |
| **Member list artist** | Friends see the artist next to your name, like Spotify |
| **Clickable everything** | Song, artist and artwork open the matching Apple Music page |
| **Search button** | One click for friends to find the track |
| **Follows Discord** | Starts when Discord starts, stops when Discord stops |
| **Silent when idle** | Shows nothing unless Apple Music is actually playing |
| **Featherweight** | Runs in Windows Efficiency Mode (green leaf), near zero CPU while sleeping |
| **Clean installer** | Install, Update and Uninstall from one window, no developer account needed |

## Installation

### Windows

1. Download `AppleMusicCord_Setup_v1.0.exe` from the [Releases](../../releases) page.
2. Run it. It installs in a couple of seconds and starts immediately.

Done. AppleMusicCord starts with Windows, waits quietly until Discord is running and updates your status whenever Apple Music plays. A small background watcher stays running so your status appears the instant Discord opens; it uses Windows Efficiency Mode and near-zero resources.

To remove it, use **Settings > Apps > AppleMusicCord > Uninstall** (or Add/Remove Programs) for a full clean removal.

### macOS (experimental)

1. Download `AppleMusicCord-Setup-macOS.zip` from the [Releases](../../releases) page and unzip it.
2. Right click the app, choose **Open** and confirm (the build is unsigned, macOS warns once).
3. Click **Install** and allow control of the Music app when macOS asks.

### Linux (experimental)

Reads Apple Music through MPRIS, so it works with [Cider](https://cider.sh) or any MPRIS-aware player.

1. Install the runtime deps: `sudo apt install playerctl python3-tk` (or your distro's equivalent).
2. Download `AppleMusicCord-Setup-Linux` from the [Releases](../../releases) page.
3. Make it executable (`chmod +x AppleMusicCord-Setup-Linux`), run it and click **Install**. It autostarts via a `.desktop` entry.

**Updating:** run the setup again. It detects your installed version and the button becomes **Update**.

**Uninstalling:** run the setup and click **Uninstall**. Every file and the autostart entry are removed.

## Building from source

Every release is built automatically by [GitHub Actions](../../actions) on clean Windows and macOS machines, so you never have to build anything yourself. If you still want to:

**Requirements:** Python 3.10 or newer, the Apple Music app and the Discord desktop app.

### Windows

```bat
git clone https://github.com/nionx101/AppleMusicCord.git
cd AppleMusicCord
build_exe.bat
```

The installer is created at `dist\AppleMusicCord-Setup.exe`. For a quick test without building, run `start.bat` to launch the tracker with a visible console.

### macOS (experimental)

The tracker reads the Music app through AppleScript and autostarts with a LaunchAgent.

```bash
git clone https://github.com/nionx101/AppleMusicCord.git
cd AppleMusicCord
sh build_macos.sh
```

Run `dist/AppleMusicCord-Setup` and click **Install**. macOS asks once for permission to control the Music app, click Allow.

## How it works

AppleMusicCord reads the system media session (the same data your volume overlay shows) to know what Apple Music is playing, then sends it to the Discord desktop app over the local Rich Presence connection. Album art and links come from the public iTunes Search API.

It never touches Discord's own files, never asks for your Apple or Discord login and sends nothing to any third party. Because it talks to Discord the official way, it survives every Discord update and does not break the terms of service like client mods do.

## Troubleshooting

| Problem | Fix |
|---|---|
| No status appears | Make sure the Discord **desktop** app is running, then check Discord Settings > Activity Privacy > **Share your detected activity** |
| Status appears but no artwork | The song was not found in the Apple catalog, artwork falls back to the Apple Music logo |
| Buttons not clickable on my own profile | Discord hides presence buttons from yourself, other people see and can use them |
| Setup window looks basic | The modern window needs Microsoft WebView2 (preinstalled on Windows 11), a simple fallback window opens instead |
| Something crashed | Check `applemusiccord.log` next to the exe and [open an issue](../../issues) with the last lines |

## Contributing

Issues and pull requests are welcome. If you found a bug, include your `applemusiccord.log` and your Windows or macOS version.

## Credits

- [AMWin-RP](https://github.com/PKBeam/AMWin-RP) for the public "Apple Music" Discord application
- [pypresence](https://github.com/qwertyquerty/pypresence) for the Discord RPC connection
- [pywebview](https://pywebview.flowrl.com/) for the installer window
- Apple's iTunes Search API for artwork and links

## License

Released under the [MIT License](LICENSE). You are free to copy and modify this project as long as the copyright notice stays in place.

<div align="center">
Made by <a href="https://github.com/nionx101">nionx101</a>
</div>
