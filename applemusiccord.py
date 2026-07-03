"""AppleMusicCord - Apple Music on Discord, like Spotify.

Run without arguments  -> setup window (Install / Uninstall buttons).
Run with --run         -> tracker (shows presence only while Discord is
                          running and Apple Music is playing; started
                          automatically with Windows after Install).
"""

import asyncio
import json
import os
import shutil
import subprocess
import sys
import threading
import time
import traceback
from pathlib import Path
from urllib.parse import parse_qs, quote, urlencode, urlsplit, urlunsplit

import requests
from pypresence import Presence

try:
    from pypresence import ActivityType  # pypresence >= 4.3
    HAS_ACTIVITY_TYPE = True
except ImportError:
    HAS_ACTIVITY_TYPE = False

if sys.platform == "win32":
    try:
        from winrt.windows.media.control import (
            GlobalSystemMediaTransportControlsSessionManager as MediaManager,
        )
    except ImportError:
        from winsdk.windows.media.control import (
            GlobalSystemMediaTransportControlsSessionManager as MediaManager,
        )
else:
    MediaManager = None

APP_NAME = "AppleMusicCord"
VERSION = "1.0"
# Public "Apple Music" Discord app (from the AMWin-RP project), so the status
# says "Listening to Apple Music" everywhere - no developer portal needed.
DEFAULT_CLIENT_ID = "1066220978406953012"
IS_WINDOWS = sys.platform == "win32"
IS_MAC = sys.platform == "darwin"
IS_LINUX = sys.platform.startswith("linux")
if IS_WINDOWS:
    INSTALL_DIR = Path(os.environ.get("LOCALAPPDATA", ".")) / APP_NAME
    # logs / caches live in a SEPARATE folder so they never lock or pre-create
    # the install folder (that caused the install "file already exists" error)
    DATA_DIR = Path(os.environ.get("LOCALAPPDATA", ".")) / (APP_NAME + ".data")
elif IS_MAC:
    INSTALL_DIR = Path.home() / "Library" / "Application Support" / APP_NAME
    DATA_DIR = Path.home() / "Library" / "Application Support" / (APP_NAME + ".data")
else:
    INSTALL_DIR = Path.home() / ".local" / "share" / APP_NAME
    DATA_DIR = Path.home() / ".local" / "share" / (APP_NAME + ".data")
RUN_KEY = r"Software\Microsoft\Windows\CurrentVersion\Run"
LAUNCH_AGENT = Path.home() / "Library" / "LaunchAgents" / "com.nionx101.applemusiccord.plist"
AUTOSTART_DESKTOP = Path.home() / ".config" / "autostart" / "applemusiccord.desktop"
PLIST_TEMPLATE = """<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>com.nionx101.applemusiccord</string>
<key>ProgramArguments</key><array>{args}</array>
<key>RunAtLoad</key><true/>
</dict></plist>
"""
DESKTOP_TEMPLATE = """[Desktop Entry]
Type=Application
Name=AppleMusicCord
Exec={exec}
X-GNOME-Autostart-enabled=true
NoDisplay=true
"""
DISCORD_EXES = ("discord.exe", "discordptb.exe", "discordcanary.exe")
FROZEN = getattr(sys, "frozen", False)
NO_WINDOW = 0x08000000  # CREATE_NO_WINDOW
PID_FILE = INSTALL_DIR / "app.pid"

POLL_SECONDS = 2
SEEK_TOLERANCE = 3
PLAYING = 4

track_cache: dict[str, tuple[str | None, str, str, str]] = {}


def _log_path() -> Path:
    """Logs live in DATA_DIR, kept separate from the install folder so the
    setup never pre-creates or locks the folder it is about to install into."""
    for base in (DATA_DIR, Path.home() / ".applemusiccord",
                 Path(os.environ.get("TEMP", "/tmp"))):
        try:
            base.mkdir(parents=True, exist_ok=True)
            return base / "applemusiccord.log"
        except Exception:
            continue
    return Path("applemusiccord.log")


def log(msg: str) -> None:
    line = f"[{time.strftime('%Y-%m-%d %H:%M:%S')}] {msg}"
    try:
        print(line, flush=True)
    except Exception:
        pass
    try:
        p = _log_path()
        if p.exists() and p.stat().st_size > 1_000_000:
            p.unlink()
        with open(p, "a", encoding="utf-8") as f:
            f.write(line + "\n")
    except Exception:
        pass


# ---------------------------------------------------------------- tracker ---

def load_client_id() -> str:
    base = Path(sys.executable).parent if FROZEN else Path(__file__).parent
    cfg = base / "config.json"
    try:
        cid = json.loads(cfg.read_text())["discord_client_id"]
        if cid and "PASTE" not in cid:
            return cid
    except Exception:
        pass
    return DEFAULT_CLIENT_ID


def _run(cmd: list[str]):
    kwargs = {"capture_output": True, "text": True}
    if IS_WINDOWS:
        kwargs["creationflags"] = NO_WINDOW
    return subprocess.run(cmd, **kwargs)


def set_efficiency_mode() -> None:
    """Run with Windows EcoQoS so Task Manager shows the green leaf."""
    if not IS_WINDOWS:
        return
    try:
        import ctypes
        from ctypes import wintypes

        class PowerThrottling(ctypes.Structure):
            _fields_ = [("Version", wintypes.ULONG),
                        ("ControlMask", wintypes.ULONG),
                        ("StateMask", wintypes.ULONG)]

        state = PowerThrottling(1, 0x1, 0x1)  # enable EcoQoS
        handle = ctypes.windll.kernel32.GetCurrentProcess()
        ctypes.windll.kernel32.SetProcessInformation(
            handle, 4, ctypes.byref(state), ctypes.sizeof(state))
        ctypes.windll.kernel32.SetPriorityClass(handle, 0x40)  # idle priority
    except Exception:
        pass


def discord_running() -> bool:
    try:
        if IS_WINDOWS:
            out = _run(["tasklist", "/FO", "CSV", "/NH"]).stdout.lower()
            return any(exe in out for exe in DISCORD_EXES)
        return _run(["pgrep", "-x", "Discord"]).returncode == 0
    except Exception:
        return False


async def get_apple_music_session():
    manager = await MediaManager.request_async()
    for session in manager.get_sessions():
        app_id = (session.source_app_user_model_id or "").lower()
        if "applemusic" in app_id or "itunes" in app_id:
            return session
    return None


def split_artist_album(raw: str) -> tuple[str, str]:
    """Apple Music on Windows reports 'Artist — Album' in one field."""
    parts = raw.split(" — ")
    artist = parts[0].strip()
    album = parts[1].strip() if len(parts) > 1 else ""
    return artist, album


async def get_now_playing():
    session = await get_apple_music_session()
    if session is None:
        return None
    if session.get_playback_info().playback_status != PLAYING:
        return None
    props = await session.try_get_media_properties_async()
    timeline = session.get_timeline_properties()
    title = props.title or "Unknown"
    artist, album = split_artist_album(props.artist or "Unknown artist")
    album = props.album_title or album
    for suffix in (" - Single", " - EP"):
        if album.endswith(suffix):
            album = album[: -len(suffix)].strip()
    if album == title:
        album = ""  # a single named after the song - skip the album row
    return {
        "title": title,
        "artist": artist,
        "album": album,
        "position": timeline.position.total_seconds(),
        "duration": timeline.end_time.total_seconds(),
    }


MAC_SEP = "|~|"
MAC_SCRIPT = '''
tell application "System Events"
    if not (exists process "Music") then return ""
end tell
tell application "Music"
    if player state is not playing then return ""
    set t to name of current track
    set a to artist of current track
    set al to album of current track
    set p to player position
    set d to duration of current track
    return t & "|~|" & a & "|~|" & al & "|~|" & p & "|~|" & d
end tell
'''


def get_now_playing_mac():
    try:
        out = _run(["osascript", "-e", MAC_SCRIPT]).stdout.strip()
    except Exception:
        return None
    parts = out.split(MAC_SEP)
    if len(parts) != 5:
        return None
    title, artist, album, pos, dur = (p.strip() for p in parts)
    if album == title:
        album = ""
    try:
        position = float(pos.replace(",", "."))
        duration = float(dur.replace(",", "."))
    except ValueError:
        position = duration = 0.0
    return {
        "title": title or "Unknown",
        "artist": artist or "Unknown artist",
        "album": album,
        "position": position,
        "duration": duration,
    }


def get_now_playing_linux():
    """Read the currently playing track over MPRIS via playerctl.

    Works with Apple Music through Cider or any MPRIS-aware player.
    """
    try:
        players = _run(["playerctl", "-l"]).stdout.split()
    except Exception:
        return None
    if not players:
        return None
    # prefer an Apple Music style player, then whatever else is playing
    pref = [p for p in players if any(k in p.lower() for k in ("cider", "apple", "music"))]
    order = pref + [p for p in players if p not in pref]
    for player in order:
        try:
            if _run(["playerctl", "-p", player, "status"]).stdout.strip() != "Playing":
                continue
            meta = _run(["playerctl", "-p", player, "metadata", "--format",
                         "{{title}}|~|{{artist}}|~|{{album}}|~|{{mpris:length}}"]).stdout.strip()
            pos = _run(["playerctl", "-p", player, "position"]).stdout.strip()
        except Exception:
            continue
        parts = meta.split("|~|")
        if len(parts) < 4:
            continue
        title, artist, album, length = (x.strip() for x in parts[:4])
        try:
            duration = float(length) / 1_000_000 if length else 0.0
        except ValueError:
            duration = 0.0
        try:
            position = float(pos.replace(",", ".")) if pos else 0.0
        except ValueError:
            position = 0.0
        if album == title:
            album = ""
        return {
            "title": title or "Unknown",
            "artist": artist or "Unknown artist",
            "album": album,
            "position": position,
            "duration": duration,
        }
    return None


def now_playing():
    if IS_MAC:
        return get_now_playing_mac()
    if IS_LINUX:
        return get_now_playing_linux()
    return asyncio.run(get_now_playing())


def _clean_link(url: str) -> str:
    """Turn itunes.apple.com API links into clean music.apple.com links.

    Keeps the ?i= song id (needed to open the right track in an album)
    and the artist id number at the end of artist links.
    """
    parts = urlsplit(url)
    qs = parse_qs(parts.query)
    keep = {"i": qs["i"][0]} if "i" in qs else {}
    return urlunsplit(("https", "music.apple.com", parts.path, urlencode(keep), ""))


def lookup_track(artist: str, title: str) -> tuple[str | None, str, str, str]:
    """Return (artwork, search_link, song_link, artist_link)."""
    key = f"{artist} {title}"
    if key in track_cache:
        return track_cache[key]
    artwork = None
    search_link = f"https://music.apple.com/us/search?term={quote(key)}"
    song_link = search_link
    artist_link = f"https://music.apple.com/us/search?term={quote(artist)}"
    try:
        r = requests.get(
            "https://itunes.apple.com/search",
            params={"term": key, "media": "music", "limit": 1},
            timeout=5,
        )
        results = r.json().get("results")
        if results:
            artwork = results[0]["artworkUrl100"].replace("100x100", "512x512")
            if results[0].get("trackViewUrl"):
                song_link = _clean_link(results[0]["trackViewUrl"])
            if results[0].get("artistViewUrl"):
                artist_link = _clean_link(results[0]["artistViewUrl"])
    except Exception:
        pass
    track_cache[key] = (artwork, search_link, song_link, artist_link)
    return artwork, search_link, song_link, artist_link


def update_presence(rpc: Presence, track: dict) -> None:
    now = time.time()
    artwork, search_link, song_link, artist_link = lookup_track(track["artist"], track["title"])
    activity = {
        "type": 2,  # Listening
        "status_display_type": 1,  # member list shows the artist, like Spotify
        "details": track["title"],
        "details_url": song_link,   # click the song name -> song page
        "state": track["artist"],
        "state_url": artist_link,   # click the artist -> artist page
        "assets": {"large_image": artwork or "applemusic1024x", "large_url": song_link},
        "buttons": [{"label": "Search on Apple Music", "url": search_link}],
    }
    if track["duration"] > 0:
        activity["timestamps"] = {
            "start": int(now - track["position"]),
            "end": int(now - track["position"] + track["duration"]),
        }
    try:
        rpc.send_data(1, {
            "cmd": "SET_ACTIVITY",
            "args": {"pid": os.getpid(), "activity": activity},
            "nonce": str(now),
        })
        rpc.loop.run_until_complete(rpc.read_output())
    except Exception:
        # fallback: plain pypresence update (no member-list artist)
        kwargs = dict(
            details=track["title"],
            state=track["artist"],
            large_image=artwork or "applemusic1024x",
            buttons=[{"label": "Search on Apple Music", "url": search_link}],
        )
        if track["duration"] > 0:
            kwargs["start"] = int(now - track["position"])
            kwargs["end"] = int(now - track["position"] + track["duration"])
        if HAS_ACTIVITY_TYPE:
            kwargs["activity_type"] = ActivityType.LISTENING
        rpc.update(**kwargs)


def run_tracker() -> None:
    set_efficiency_mode()
    try:
        PID_FILE.parent.mkdir(parents=True, exist_ok=True)
        PID_FILE.write_text(str(os.getpid()))
    except Exception:
        pass
    client_id = load_client_id()
    log("Tracker started - waiting for Discord.")
    while True:
        # wait for Discord to start
        if not discord_running():
            time.sleep(10)
            continue
        rpc = Presence(client_id)
        try:
            rpc.connect()
            log("Connected to Discord.")
        except Exception:
            time.sleep(10)
            continue
        last_shown = None
        expected_end = 0.0
        # work until Discord stops (double-check so one hiccup can't kill it)
        while True:
            if not discord_running():
                time.sleep(2)
                if not discord_running():
                    break
            try:
                track = now_playing()
                if track is None:
                    if last_shown is not None:
                        rpc.clear()
                        last_shown = None
                        log("Nothing playing - status cleared.")
                else:
                    shown = (track["title"], track["artist"])
                    end_ts = time.time() - track["position"] + track["duration"]
                    if shown != last_shown or abs(end_ts - expected_end) > SEEK_TOLERANCE:
                        update_presence(rpc, track)
                        expected_end = end_ts
                        if shown != last_shown:
                            log(f"Now playing: {track['title']} - {track['artist']}")
                    last_shown = shown
            except Exception:
                log("Tracker error:\n" + traceback.format_exc())
                break
            time.sleep(POLL_SECONDS)
        try:
            rpc.clear()
            rpc.close()
        except Exception:
            pass
        log("Discord stopped - sleeping until it comes back.")
        time.sleep(5)


# -------------------------------------------------------------- installer ---

def installed_target() -> Path:
    if FROZEN:
        # always canonical on Windows - the setup exe may be named
        # AppleMusicCord_Setup_vX.exe but the installed app is AppleMusicCord.exe
        if IS_WINDOWS:
            return INSTALL_DIR / f"{APP_NAME}.exe"
        return INSTALL_DIR / Path(sys.executable).name
    return INSTALL_DIR / f"{APP_NAME}.py"


def installed_version() -> str | None:
    try:
        return json.loads((INSTALL_DIR / "config.json").read_text()).get("version")
    except Exception:
        return None


def kill_installed() -> None:
    """Kill only the installed tracker (via its PID file), never this setup."""
    try:
        pid = int(PID_FILE.read_text().strip())
    except Exception:
        pid = None
    if pid:
        if IS_WINDOWS:
            _run(["taskkill", "/F", "/PID", str(pid)])
        else:
            _run(["kill", "-9", str(pid)])
        return
    # no pid file (older install): fall back to a --run-only match
    if IS_WINDOWS:
        _run(["powershell", "-NoProfile", "-Command",
              "Get-CimInstance Win32_Process -Filter \"Name='%s.exe'\" | "
              "Where-Object { $_.CommandLine -like '*--run*' } | "
              "ForEach-Object { Stop-Process -Id $_.ProcessId -Force }" % APP_NAME])
    else:
        _run(["pkill", "-f", f"{APP_NAME} --run"])


def start_command(target: Path) -> list[str]:
    if FROZEN:
        return [str(target), "--run"]
    if IS_WINDOWS:
        pythonw = Path(sys.executable).parent / "pythonw.exe"
        runner = pythonw if pythonw.exists() else Path(sys.executable)
    else:
        runner = Path(sys.executable)
    return [str(runner), str(target), "--run"]


def do_install() -> str:
    kill_installed()
    time.sleep(1)
    if FROZEN:
        exe = Path(sys.executable)
        payload = Path(getattr(sys, "_MEIPASS", "no-meipass")) / "app"
        is_onedir = (exe.parent / "_internal").exists() or (
            getattr(sys, "_MEIPASS", "") and Path(sys._MEIPASS).parent == exe.parent)
        if payload.is_dir():
            # single-file setup exe (AppleMusicCord_Setup_vX.exe): the real
            # onedir app ships inside it under "app" - unpack that
            shutil.rmtree(INSTALL_DIR, ignore_errors=True)
            shutil.copytree(payload, INSTALL_DIR, dirs_exist_ok=True)
        elif is_onedir:
            # copy the whole app folder so WebView2's files sit stably on disk
            # (this is what fixes the "works only after 3 restarts" freeze)
            if exe.parent.resolve() != INSTALL_DIR.resolve():
                shutil.rmtree(INSTALL_DIR, ignore_errors=True)
                shutil.copytree(exe.parent, INSTALL_DIR, dirs_exist_ok=True)
        else:  # onefile (mac/linux)
            INSTALL_DIR.mkdir(parents=True, exist_ok=True)
            shutil.copy2(exe, INSTALL_DIR / exe.name)
    else:
        INSTALL_DIR.mkdir(parents=True, exist_ok=True)
        shutil.copy2(Path(__file__), installed_target())
    target = installed_target()
    (INSTALL_DIR / "config.json").write_text(
        json.dumps({"discord_client_id": load_client_id(), "version": VERSION}, indent=2)
    )
    cmd = start_command(target)
    if IS_WINDOWS:
        import winreg
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, RUN_KEY, 0, winreg.KEY_SET_VALUE) as key:
            winreg.SetValueEx(key, APP_NAME, 0, winreg.REG_SZ,
                              " ".join(f'"{p}"' if " " in p else p for p in cmd))
        subprocess.Popen(cmd, creationflags=NO_WINDOW, cwd=str(INSTALL_DIR))
    elif IS_MAC:
        os.chmod(target, 0o755)
        LAUNCH_AGENT.parent.mkdir(parents=True, exist_ok=True)
        args = "".join(f"<string>{p}</string>" for p in cmd)
        LAUNCH_AGENT.write_text(PLIST_TEMPLATE.format(args=args))
        _run(["launchctl", "unload", str(LAUNCH_AGENT)])
        _run(["launchctl", "load", str(LAUNCH_AGENT)])
        subprocess.Popen(cmd, cwd=str(INSTALL_DIR))
    else:  # Linux
        os.chmod(target, 0o755)
        AUTOSTART_DESKTOP.parent.mkdir(parents=True, exist_ok=True)
        exec_line = " ".join(f'"{p}"' if " " in p else p for p in cmd)
        AUTOSTART_DESKTOP.write_text(DESKTOP_TEMPLATE.format(exec=exec_line))
        subprocess.Popen(cmd, cwd=str(INSTALL_DIR))
    return f"Installed v{VERSION}! It now starts and stops with Discord."


def do_uninstall() -> str:
    kill_installed()
    time.sleep(1)
    if IS_WINDOWS:
        import winreg
        try:
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, RUN_KEY, 0, winreg.KEY_SET_VALUE) as key:
                winreg.DeleteValue(key, APP_NAME)
        except OSError:
            pass
    elif IS_MAC:
        _run(["launchctl", "unload", str(LAUNCH_AGENT)])
        try:
            LAUNCH_AGENT.unlink()
        except OSError:
            pass
    else:  # Linux
        try:
            AUTOSTART_DESKTOP.unlink()
        except OSError:
            pass
    shutil.rmtree(INSTALL_DIR, ignore_errors=True)
    shutil.rmtree(DATA_DIR, ignore_errors=True)
    # WebView2 cache in TEMP is used by this running setup, so it clears on exit
    try:
        webcache = Path(os.environ.get("TEMP", ".")) / "AppleMusicCord-webview"
        shutil.rmtree(webcache, ignore_errors=True)
    except Exception:
        pass
    if installed_target().exists():
        return "Uninstalled the app. A few cache files will clear when you close this window."
    return "Uninstalled - all files and autostart removed."


BG = "#101010"
FG_DIM = "#8f8f8f"
GRAD_PINK = ["#A00235", "#BB043D", "#FC012F", "#F92B8A"]
GRAD_GRAY = ["#3F3F3F", "#4A4A4A"]


def _hex_to_rgb(c: str) -> tuple[int, int, int]:
    return int(c[1:3], 16), int(c[3:5], 16), int(c[5:7], 16)


def _gradient_row(colors: list[str], width: int) -> list[str]:
    out = []
    n = len(colors) - 1
    for x in range(width):
        t = x / max(width - 1, 1)
        seg = min(int(t * n), n - 1)
        lt = t * n - seg
        c1, c2 = _hex_to_rgb(colors[seg]), _hex_to_rgb(colors[seg + 1])
        rgb = tuple(int(a + (b - a) * lt) for a, b in zip(c1, c2))
        out.append("#%02x%02x%02x" % rgb)
    return out


def run_gui_tk() -> None:
    import tkinter as tk

    root = tk.Tk()
    root.title(f"{APP_NAME} Setup")
    root.configure(bg=BG)
    root.overrideredirect(True)
    w, h = 560, 440
    x = (root.winfo_screenwidth() - w) // 2
    y = (root.winfo_screenheight() - h) // 2
    root.geometry(f"{w}x{h}+{x}+{y}")
    try:
        base = Path(getattr(sys, "_MEIPASS", Path(__file__).parent))
        root.iconbitmap(str(base / "icon_installer.ico"))
    except Exception:
        pass

    # show borderless window in the taskbar
    def _show_in_taskbar() -> None:
        try:
            import ctypes
            GWL_EXSTYLE, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW = -20, 0x40000, 0x80
            hwnd = ctypes.windll.user32.GetParent(root.winfo_id())
            style = ctypes.windll.user32.GetWindowLongW(hwnd, GWL_EXSTYLE)
            style = (style & ~WS_EX_TOOLWINDOW) | WS_EX_APPWINDOW
            ctypes.windll.user32.SetWindowLongW(hwnd, GWL_EXSTYLE, style)
            root.withdraw()
            root.after(10, root.deiconify)
        except Exception:
            pass
    root.after(10, _show_in_taskbar)

    def rounded_gradient(width: int, height: int, radius: int, colors: list[str]):
        img = tk.PhotoImage(width=width, height=height)
        img.put("{" + " ".join(_gradient_row(colors, width)) + "}",
                to=(0, 0, width, height))
        r2 = radius * radius
        for right in (0, 1):
            for bottom in (0, 1):
                cx = radius if not right else width - radius - 1
                cy = radius if not bottom else height - radius - 1
                xs = 0 if not right else width - radius
                ys = 0 if not bottom else height - radius
                for dx in range(radius):
                    for dy in range(radius):
                        px, py = xs + dx, ys + dy
                        if (px - cx) ** 2 + (py - cy) ** 2 > r2:
                            img.put(BG, (px, py))
        return img

    def make_button(parent, text, colors, width=230, height=52, radius=16):
        img = rounded_gradient(width, height, radius, colors)
        c = tk.Canvas(parent, width=width, height=height, bg=BG,
                      highlightthickness=0, bd=0, cursor="hand2")
        c.create_image(0, 0, anchor="nw", image=img)
        c.text_id = c.create_text(width // 2, height // 2, text=text,
                                  fill="white", font=("Segoe UI", 11, "bold"))
        c.image = img
        return c

    # ---- custom title bar ----
    bar = tk.Frame(root, bg=BG, height=40)
    bar.pack(fill="x", side="top")
    logo_img = rounded_gradient(26, 26, 8, GRAD_PINK)
    logo = tk.Canvas(bar, width=26, height=26, bg=BG, highlightthickness=0, bd=0)
    logo.create_image(0, 0, anchor="nw", image=logo_img)
    logo.create_text(13, 13, text="♪", fill="white", font=("Segoe UI", 11, "bold"))
    logo.image = logo_img
    logo.pack(side="left", padx=(14, 0), pady=7)
    title_lbl = tk.Label(bar, text=f"{APP_NAME} Setup", bg=BG, fg="white",
                         font=("Segoe UI", 10))
    title_lbl.pack(side="left", padx=(8, 0))

    close_l = tk.Label(bar, text="✕", bg=BG, fg="white",
                       font=("Segoe UI", 11), padx=16, cursor="hand2")
    close_l.pack(side="right", fill="y")
    min_l = tk.Label(bar, text="–", bg=BG, fg="white",
                     font=("Segoe UI", 11, "bold"), padx=12, cursor="hand2")
    min_l.pack(side="right", fill="y")
    close_l.bind("<Button-1>", lambda e: root.destroy())
    close_l.bind("<Enter>", lambda e: close_l.config(bg="#c62828"))
    close_l.bind("<Leave>", lambda e: close_l.config(bg=BG))
    min_l.bind("<Enter>", lambda e: min_l.config(bg="#2a2a2a"))
    min_l.bind("<Leave>", lambda e: min_l.config(bg=BG))

    def minimize(_e=None):
        root.overrideredirect(False)
        root.iconify()

    def on_map(_e=None):
        root.overrideredirect(True)
    min_l.bind("<Button-1>", minimize)
    root.bind("<Map>", on_map)

    def start_move(e):
        root._drag = (e.x_root - root.winfo_x(), e.y_root - root.winfo_y())

    def on_move(e):
        dx, dy = getattr(root, "_drag", (0, 0))
        root.geometry(f"+{e.x_root - dx}+{e.y_root - dy}")
    for widget in (bar, title_lbl, logo):
        widget.bind("<Button-1>", start_move)
        widget.bind("<B1-Motion>", on_move)

    # ---- content ----
    tk.Label(root, text="Apple Music x Discord", bg=BG, fg="white",
             font=("Segoe UI", 17, "bold")).pack(pady=(26, 2))
    tk.Label(root, text="Show Apple Music On Discord, Discord Rich Presence (RPC)",
             bg=BG, fg=FG_DIM, font=("Segoe UI", 10)).pack()

    body = tk.Frame(root, bg=BG)
    body.pack(fill="x", padx=56, pady=(28, 0))
    tk.Label(body, text="Install location:", bg=BG, fg=FG_DIM,
             font=("Segoe UI", 10)).pack(anchor="w")
    path_l = tk.Label(body, text=str(INSTALL_DIR), bg=BG, fg="#b8b8b8",
                      font=("Segoe UI", 10, "underline"), cursor="hand2")
    path_l.pack(anchor="w")

    def open_folder(_e=None):
        try:
            if INSTALL_DIR.exists():
                if IS_WINDOWS:
                    os.startfile(str(INSTALL_DIR))
                elif IS_MAC:
                    subprocess.run(["open", str(INSTALL_DIR)])
                else:
                    subprocess.run(["xdg-open", str(INSTALL_DIR)])
        except Exception:
            pass
    path_l.bind("<Button-1>", open_folder)

    info = tk.Label(body, text="", bg=BG, fg=FG_DIM, font=("Segoe UI", 10))
    info.pack(anchor="w", pady=(8, 0))
    status = tk.Label(root, text="", bg=BG, fg="#43b581",
                      font=("Segoe UI", 10, "bold"))
    status.pack(pady=(10, 0))

    row = tk.Frame(root, bg=BG)
    row.pack(side="bottom", pady=26)
    install_btn = make_button(row, "Install", GRAD_PINK)
    install_btn.grid(row=0, column=0, padx=12)
    uninstall_btn = make_button(row, "Uninstall", GRAD_GRAY)
    uninstall_btn.grid(row=0, column=1, padx=12)

    def refresh() -> None:
        if installed_target().exists():
            iv = installed_version() or "?"
            if iv == VERSION:
                info.config(text=f"Installed: v{iv} (latest)", fg="#43b581")
                install_btn.itemconfigure(install_btn.text_id, text="Reinstall")
            else:
                info.config(text=f"Installed: v{iv}  -  update available: v{VERSION}",
                            fg="#e6a23c")
                install_btn.itemconfigure(install_btn.text_id, text="Update")
        else:
            info.config(text=f"Not installed (installer: v{VERSION})", fg=FG_DIM)
            install_btn.itemconfigure(install_btn.text_id, text="Install")

    busy = {"on": False}

    def guard(action):
        def wrapped(_e=None):
            if busy["on"]:
                return
            busy["on"] = True
            status.config(text="Working...", fg=FG_DIM)

            def worker():
                try:
                    msg, color = action(), "#43b581"
                except Exception as e:
                    log("Action failed:\n" + traceback.format_exc())
                    msg, color = f"Error: {e}", "#f04747"

                def done():
                    status.config(text=msg, fg=color)
                    busy["on"] = False
                    refresh()
                root.after(0, done)
            threading.Thread(target=worker, daemon=True).start()
        return wrapped

    install_btn.bind("<Button-1>", guard(do_install))
    uninstall_btn.bind("<Button-1>", guard(do_uninstall))
    refresh()
    root.mainloop()


SETUP_HTML = r"""<!DOCTYPE html>
<html><head><meta charset="utf-8"><style>
* { margin:0; padding:0; box-sizing:border-box; user-select:none; }
body { background:#101010; color:#fff; font-family:'Segoe UI',sans-serif;
       height:100vh; overflow:hidden; display:flex; flex-direction:column; }
.bar { display:flex; align-items:center; height:32px; }
.drag { flex:1; display:flex; align-items:center; gap:8px;
        padding-left:12px; height:100%; }
.drag img { width:18px; height:18px; }
.drag span { font-size:12px; }
.wbtn { width:40px; height:32px; display:flex; align-items:center;
        justify-content:center; font-size:12px; cursor:pointer; }
.wbtn:hover { background:#2a2a2a; }
#close:hover { background:#c62828; }
h1 { text-align:center; font-size:26px; margin-top:26px; }
.sub { text-align:center; color:#8f8f8f; font-size:13px; margin-top:6px; }
.info-block { margin:34px 56px 0; font-size:13px; }
.dim { color:#8f8f8f; }
#path { color:#b8b8b8; text-decoration:underline; cursor:pointer;
        margin-top:2px; display:inline-block; }
#info { margin-top:14px; color:#8f8f8f; }
#status { text-align:center; margin-top:10px; font-weight:600;
          font-size:13px; min-height:18px; }
.row { display:flex; justify-content:center; gap:26px; margin-top:auto;
       padding-bottom:30px; }
.btn { width:230px; height:52px; border:none; border-radius:14px; color:#fff;
       font-size:14px; font-weight:600; font-family:inherit; cursor:pointer;
       transition:filter .15s, transform .05s; }
.btn:hover { filter:brightness(1.12); }
.btn:active { transform:scale(.98); }
#installBtn { background:linear-gradient(100deg,#A00235,#BB043D,#FC012F,#F92B8A); }
#uninstallBtn { background:#3f3f3f; }
</style></head>
<body>
<div class="bar">
  <div class="drag pywebview-drag-region"><img src="{{LOGO}}"><span>AppleMusicCord Setup</span></div>
  <div class="wbtn" onclick="winBtn('min')">&ndash;</div>
  <div class="wbtn" id="close" onclick="winBtn('close')">&#10005;</div>
</div>
<h1>Apple Music x Discord</h1>
<div class="sub">Show Apple Music On Discord, Discord Rich Presence (RPC)</div>
<div class="info-block">
  <div class="dim">Install location:</div>
  <span id="path" onclick="if(window.pywebview)pywebview.api.open_folder()">{{PATH}}</span>
  <div id="info" style="color:{{INFOCOLOR}}">{{INFO}}</div>
</div>
<div id="status"></div>
<div class="row">
  <button class="btn" id="installBtn" onclick="act('install')">{{BTN}}</button>
  <button class="btn" id="uninstallBtn" onclick="act('uninstall')">Uninstall</button>
</div>
<script>
function $(id) { return document.getElementById(id); }
function refresh() {
  pywebview.api.state().then(function (s) {
    var info = $('info');
    var btn = $('installBtn');
    if (s.installed) {
      if (s.version === s.latest) {
        info.textContent = 'Installed: v' + s.version + ' (latest)';
        info.style.color = '#43b581';
        btn.textContent = 'Reinstall';
      } else {
        info.textContent = 'Installed: v' + s.version + '  -  update available: v' + s.latest;
        info.style.color = '#e6a23c';
        btn.textContent = 'Update';
      }
    } else {
      info.textContent = 'Not Installed (Installer: v' + s.latest + ')';
      info.style.color = '#8f8f8f';
      btn.textContent = 'Install';
    }
  });
}
function act(which) {
  if (!window.pywebview) { return; }
  var st = $('status');
  st.textContent = 'Working...';
  st.style.color = '#8f8f8f';
  document.getElementById('installBtn').style.pointerEvents = 'none';
  document.getElementById('uninstallBtn').style.pointerEvents = 'none';
  if (which === 'install') { pywebview.api.install(); } else { pywebview.api.uninstall(); }
}
window.onActionDone = function (r) {
  var st = $('status');
  st.textContent = r.msg;
  st.style.color = r.ok ? '#43b581' : '#f04747';
  document.getElementById('installBtn').style.pointerEvents = '';
  document.getElementById('uninstallBtn').style.pointerEvents = '';
  refresh();
};
function winBtn(which) {
  if (!window.pywebview) { return; }
  if (which === 'min') { pywebview.api.minimize(); } else { pywebview.api.close(); }
}
var _ready = false;
function init() {
  if (window.pywebview && window.pywebview.api) {
    if (!_ready) { _ready = true; refresh(); setInterval(refresh, 2000); }
  } else {
    setTimeout(init, 150);
  }
}
window.addEventListener('pywebviewready', init);
init();
</script>
</body></html>"""


class SetupApi:
    def __init__(self):
        # underscore-private: pywebview walks every PUBLIC attribute of the
        # js_api object to build the JS bridge, and touching a Window's
        # properties during that walk deadlocks the whole GUI (frozen window)
        self._window = None

    def state(self):
        return {
            "installed": installed_target().exists(),
            "version": installed_version() or "?",
            "latest": VERSION,
        }

    def _run_async(self, fn):
        """Do the slow work off the GUI thread so the window never freezes."""
        def worker():
            try:
                ok, msg = True, fn()
            except Exception as e:
                ok, msg = False, f"Error: {e}"
                log("Action failed:\n" + traceback.format_exc())
            payload = json.dumps({"ok": ok, "msg": msg})
            try:
                if self._window:
                    self._window.evaluate_js(f"window.onActionDone({payload})")
            except Exception:
                pass
        threading.Thread(target=worker, daemon=True).start()

    def install(self):
        self._run_async(do_install)

    def uninstall(self):
        self._run_async(do_uninstall)

    def open_folder(self):
        try:
            if INSTALL_DIR.exists():
                if IS_WINDOWS:
                    os.startfile(str(INSTALL_DIR))
                elif IS_MAC:
                    subprocess.run(["open", str(INSTALL_DIR)])
                else:
                    subprocess.run(["xdg-open", str(INSTALL_DIR)])
        except Exception:
            pass

    def minimize(self):
        if self._window:
            self._window.minimize()

    def close(self):
        if self._window:
            self._window.destroy()


# WebView2 is the default premium window on Windows. Built as a folder (onedir)
# so the engine files are stable on disk - that removes the unpack race that
# used to make it freeze until the 3rd restart. --simple forces the plain window.
USE_SIMPLE = "--simple" in sys.argv


def run_gui() -> None:
    try:
        log(f"Setup v{VERSION} starting...")
        if IS_WINDOWS and not USE_SIMPLE:
            try:
                # WebView2 cache goes to system TEMP, never the install folder
                data = Path(os.environ.get("TEMP", ".")) / "AppleMusicCord-webview"
                data.mkdir(parents=True, exist_ok=True)
                os.environ.setdefault("WEBVIEW2_USER_DATA_FOLDER", str(data))
                import webview
                log("webview engine loaded")
                _run_gui_webview(webview)
                log("setup window closed normally")
                return
            except Exception:
                log("WebView2 window failed, using native window:\n" + traceback.format_exc())
        run_gui_tk()
    except Exception:
        _crash(traceback.format_exc())


def _run_gui_webview(webview) -> None:
    import base64
    base = Path(getattr(sys, "_MEIPASS", Path(__file__).parent))
    logo = ""
    # the window bar shows the installer artwork; logo.svg is the fallback
    for name in ("applemusiccord_installer.svg", "logo.svg"):
        try:
            logo = ("data:image/svg+xml;base64,"
                    + base64.b64encode((base / name).read_bytes()).decode())
            break
        except Exception:
            continue
    # bake the current state into the page so it shows instantly
    if installed_target().exists():
        iv = installed_version() or "?"
        if iv == VERSION:
            info_text, info_color, btn_text = f"Installed: v{iv} (latest)", "#43b581", "Reinstall"
        else:
            info_text, info_color, btn_text = (
                f"Installed: v{iv}  -  update available: v{VERSION}", "#e6a23c", "Update")
    else:
        info_text, info_color, btn_text = (
            f"Not Installed (Installer: v{VERSION})", "#8f8f8f", "Install")
    html = (SETUP_HTML
            .replace("{{LOGO}}", logo)
            .replace("{{PATH}}", str(INSTALL_DIR))
            .replace("{{INFO}}", info_text)
            .replace("{{INFOCOLOR}}", info_color)
            .replace("{{BTN}}", btn_text))
    api = SetupApi()
    window = webview.create_window(
        f"{APP_NAME} Setup", html=html, js_api=api, width=610, height=470,
        frameless=True, easy_drag=True, resizable=False,
        background_color="#101010",
    )
    api._window = window

    def on_shown():
        try:
            import ctypes
            hwnd = ctypes.windll.user32.FindWindowW(None, f"{APP_NAME} Setup")
            if hwnd:
                pref = ctypes.c_int(2)  # DWMWCP_ROUND (Windows 11)
                ctypes.windll.dwmapi.DwmSetWindowAttribute(
                    hwnd, 33, ctypes.byref(pref), 4)
                # the exe icon is the app's (icon_main); the setup window gets
                # its own installer icon in the taskbar / alt-tab
                ico = base / "icon_installer.ico"
                if ico.exists():
                    IMAGE_ICON, LR_LOADFROMFILE, WM_SETICON = 1, 0x10, 0x80
                    for size, which in ((16, 0), (32, 1)):  # ICON_SMALL, ICON_BIG
                        h = ctypes.windll.user32.LoadImageW(
                            None, str(ico), IMAGE_ICON, size, size, LR_LOADFROMFILE)
                        if h:
                            ctypes.windll.user32.SendMessageW(hwnd, WM_SETICON, which, h)
        except Exception:
            pass

    window.events.shown += on_shown
    log("opening setup window")
    webview.start()


def _crash(details: str) -> None:
    log("FATAL:\n" + details)
    if IS_WINDOWS:
        try:
            import ctypes
            ctypes.windll.user32.MessageBoxW(
                None,
                f"{APP_NAME} hit an error:\n\n{details[-700:]}\n\nFull log:\n{_log_path()}",
                f"{APP_NAME} error", 0x10,
            )
        except Exception:
            pass


if __name__ == "__main__":
    try:
        if "--run" in sys.argv:
            run_tracker()
        elif "--install" in sys.argv:  # silent install from the command line
            log(do_install())
        elif "--uninstall" in sys.argv:
            log(do_uninstall())
        else:
            run_gui()
    except KeyboardInterrupt:
        pass
    except Exception:
        _crash(traceback.format_exc())
