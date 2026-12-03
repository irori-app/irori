# In-Game Overlay, Achievement Unlocks, Replay Buffer, and Capture

Platform behavior for screenshots, trailers, `gpu-screen-recorder` replay buffers, global shortcut bindings, the in-game overlay, achievement popups, and MangoHud / frame-rate limits. See [PLATFORMS.md](PLATFORMS.md) for general OS paths and packaging.

### Screenshots

The stats page's Album reads screenshots from Steam's
`userdata/<account>/760/remote/<appid>/screenshots` folders (the app id names the
game) and from the screenshot folders in the table above, where a file counts for
the play session it was taken in. Irori never moves, renames or removes them.
gamescope's own screenshots land in `/tmp` and are not read; in Steam's Game Mode
Steam saves them instead. Videos (mp4, mkv, webm, mov) in those folders and in the
replay buffer's clip folders show with a play badge and open in the system's player.
With ffmpeg on the computer (on `PATH`, Homebrew's or MacPorts' folders on macOS, or
the host's inside the Flatpak; never bundled) a clip shows a poster frame from about
two thirds in and its length, in the Album and in journal notes; without it, its
game's art.

### Trailers

A game page shows its Steam trailers (also for games of other stores linked to a Steam
app) above the screenshots, played through the computer's ffmpeg, found as for clip
posters. Sound plays through ffmpeg's PulseAudio output (PipeWire answers it too), else
ALSA, on Linux and AudioToolbox on macOS, when the ffmpeg was built with them; ffmpeg has
no sound output for Windows, where trailers stay muted. Without ffmpeg the page says so:
on Linux and macOS install it from the system's packages (`ffmpeg`; Homebrew's or
MacPorts' on macOS) and choose "Look again"; on Windows Irori offers to download the LGPL
build from github.com/BtbN/FFmpeg-Builds (linked from ffmpeg.org), asks first, and uses it
only when it matches the release's published SHA-256. Inside the Flatpak the host's
ffmpeg is used when the sandbox has none.

### Replay buffer

Linux only. With Settings › Performance › Replay buffer turned on (for every game or
for one), a game Irori starts runs with
[gpu-screen-recorder](https://git.dec05eba.com/gpu-screen-recorder/about/) beside it in
replay mode, keeping the last 15 seconds to 10 minutes in memory. Irori never bundles
it: it runs `gpu-screen-recorder` from `PATH`, else the Flatpak
`com.dec05eba.gpu_screen_recorder` (user or system install, given access to the clip
folder with `--filesystem`), and the settings link to Flathub when neither is there.
Distribution packages exist for Arch, Fedora (Copr), Nobara, openSUSE, Debian/Ubuntu
and others.

The recorder is started as
`gpu-screen-recorder -w screen -c mp4 -f <fps> -r <seconds> -bm cbr -q <kbit/s> -v no -a default_output -o <clips>/<game>`
(`-w portal -restore-portal-session yes` when the desktop should be asked once what to
record; `-w <connector>` for a chosen monitor; `default_output|default_input` mixes in
the microphone; `app:<program>` records only the game's sound, named after its
program, which needs PipeWire; no `-a` without sound; `-k h264|hevc|av1` for a chosen
codec and `-s <W>x<H>` for a size limit). The frame rate is 30, 60, 120 or 144. The
settings run `gpu-screen-recorder --info` once when shown and list its version, the
codecs the GPU encodes and the monitors it can record, and say which game records now.
A recorder that stops by itself during the session is started again after 2, 10 and
30 seconds (a run of a minute or more starts the count over), unless
`iroriReplay.restart` is off; then the buffer stops with a notice.
Quality presets are constant bitrates (10, 20, 35 and 60 Mbit/s) because a constant
bitrate keeps the buffer the same size whatever is on screen, as the recorder advises
for replays; the settings show the resulting memory, about bitrate × length (35 Mbit/s
for 60 seconds is about 250 MB). Whole-screen capture on AMD and Intel uses the
recorder's `gsr-kms-server`, which the distribution packages and a system-wide Flatpak
install set up; a user Flatpak install asks for a password or needs portal capture.

A clip is saved by sending the recorder SIGUSR1. The recorder process is found by its
`-o` folder, so the Flatpak's process inside its sandbox is found like a native one.
It prints the saved `Replay_<date>_<time>.mp4`, which Irori renames to
`<game> <date> <time>.mp4`, links in that day's journal note of the game (unless
`iroriReplay.journal` is off), and confirms with a notice (a desktop notification while
the game has focus). The session's end sends SIGINT, which stops the recorder without
saving. Ways to save:

- a controller: hold Guide and press X (Square on PlayStation, X on Nintendo layouts),
  read by Irori's controller thread also while the game has the window; Guide's release
  then does not toggle Big Picture;
- the tray menu's "Save clip" and the command palette, while the buffer records;
- a keyboard shortcut, set up with a second one that takes a screenshot (see
  [Clip and screenshot keys](#clip-and-screenshot-keys));
- `irori --save-clip`, which hands the request to the running Irori.

### Clip and screenshot keys

Only the desktop sees keys pressed in another program's window, and Irori never reads
keyboards from `/dev/input`. Settings → Performance → Replay buffer → "Set up shortcuts"
(or turning the buffer on) tries, in order (`irori_services::replay::bindings::sources`):

1. **The XDG GlobalShortcuts portal** (KDE Plasma 6, GNOME 48, Hyprland). Irori
   registers as `app.irori.Irori` through the host app registry, asks for two shortcuts,
   "save-clip" (Alt+F10 suggested) and "screenshot" (Alt+F12), and lets the desktop
   assign and change the keys. The settings show each one's keys.
2. **X11 sessions** without it (i3, Xfce, Openbox, bspwm…): Irori grabs Alt+F10 and
   Alt+F12 on the root window with `XGrabKey` (x11rb's own connection, with Caps Lock and
   Num Lock on or off), and a thread blocked on the X server hears them, a held key
   counting once. Never under Wayland, where XWayland only sees keys while one of its
   windows has the focus. A key another program holds fails the grab, and Irori goes on
   to the commands.
3. **Commands** everywhere else (Sway, river, niri, Wayfire, labwc and other wlroots
   compositors): `irori --save-clip` and `irori --screenshot` reach the running Irori
   through its single-instance channel (they never start Irori; with none running they
   exit 1). The settings name the compositor (from `XDG_CURRENT_DESKTOP`, `SWAYSOCK`,
   `HYPRLAND_INSTANCE_SIGNATURE`, `NIRI_SOCKET`) and show the exact lines for its file,
   with a Copy button, for example in `~/.config/sway/config`:

   ```text
   bindsym Mod1+F10 exec irori --save-clip
   bindsym Mod1+F12 exec irori --screenshot
   ```

   The command is `flatpak run app.irori.Irori` inside Irori's Flatpak, the AppImage's
   path from an AppImage, `irori` when `PATH` finds this program, else its full path.
   An unknown desktop gets the two commands to bind in its keyboard settings.

The clip key saves while the buffer records; the screenshot key takes one of the running
game (`Backend::take_screenshot`), or of the desktop when none runs. The shortcuts are
set up only while the replay buffer is on, so Alt+F10 and Alt+F12 stay free otherwise.
macOS and Windows have no replay buffer; there the commands still work, and the in-game
overlay's Ctrl+Shift+O and its screenshot button take screenshots.

The same session asks for a third shortcut, "quick-launch" (Ctrl+Alt+K suggested; the
X11 grab takes it when it is free, else its command is offered alone), which opens the
quick launcher: the command palette in a window of its own. General → Tray and window →
"Open the quick launcher with a shortcut" sets the session up when Irori starts without
waiting for the replay buffer, and shows its keys, or the line that binds
`irori --quick-launch` (for example `bindsym Ctrl+Mod1+k exec irori --quick-launch` for
Sway). On macOS and Windows the setting registers ⌃⌥K / Ctrl+Alt+K itself
(`RegisterEventHotKey`, `RegisterHotKey`, the in-game overlay's registration with a key
id of its own), which needs no permission; another program holding the keys leaves the
command to bind. `irori://quick-launch` opens it as well.

Clips land in `Videos/Irori/<game>/` (or the chosen folder), one folder per game named
after its title, which is how the Album finds the game; a folder whose game left the
library is matched to sessions by time like screenshots.

Cost. The capture and the encoding happen in the recorder's own process, on the GPU's
video encoder; Irori only waits on the recorder's output pipe and polls nothing. Measured
on Fedora/Nobara (KDE Plasma 6, Wayland, Radeon RX 7900) with Irori's backend running
headless for 20 seconds before and after starting a buffer, with a stand-in that behaves
like the recorder's replay mode:

| | Buffer off | Buffer on |
| --- | --- | --- |
| Irori CPU time in 20 s | 0 ticks (< 10 ms) | 0 ticks (< 10 ms) |
| Irori resident memory | 13.8 MB | 17.3 MB (+3.4 MB: the pipe reader and the portal connection of the clip shortcut) |

Saving a clip lists the processes once (to find the recorder) and renames one file;
stopping took 111 ms. The recorder's own memory is the buffer above (bitrate × length)
plus its encoder. It was not installed on the machine these numbers come from, so its
CPU and GPU cost while a game runs still has to be measured with the real program.

### In-game overlay (beta)

Off by default on every system (Settings › General › Controller › "In-game
overlay", `iroriOverlay.enabled`). With it on, the controller's Guide button over a
game Irori started (and on Windows and macOS also Ctrl+Shift+O, ⌃⇧O on a Mac) opens a
panel above the game instead of switching to Big Picture.
LB/RB switch its tabs, A/B and the D-pad or left stick move, and Guide or B close it;
after a click on it the keyboard works too (arrows, Enter, Escape, Page Up/Down).

- **Home**: the system's volume (the default output) and the game's (its streams
  together), changed with Left/Right and muted with A; the sound output, switched
  with Left/Right or A (Linux: `pactl set-default-sink`, the game's streams moved
  along; macOS: Core Audio's default output device; Windows: the default device for
  every role through the undocumented `IPolicyConfig` Windows' own sound settings use);
  with a microphone, its level (Left/Right) and mute (A), and the microphone in use,
  switched the same way (Linux: `pactl`'s default source, the outputs' monitors left
  out; macOS: Core Audio's default input device, muted through its mute switch, else
  by its level; Windows: the default capture device, through `IPolicyConfig`);
  a screenshot; saving a clip while the replay buffer records the session; the game's
  play status (Left/Right or A step through them); Back to the game (closes the overlay
  and brings the game's window to the front, see below); Back to Irori
  (the main window, reopened from the tray if it was closed); quitting the game, which
  asks first with Cancel focused and then stops it as the game page's Stop does.

"Back to the game" (the overlay, and the command palette while a game runs) looks for a
window owned by the session's processes (the process Irori started, what descends from
it, on Linux its process group too): Hyprland's `hyprctl clients -j` and
`dispatch focuswindow`, sway's `get_tree` and `[con_id=…] focus`, else X11's
`_NET_CLIENT_LIST`/`_NET_WM_PID` and a pager's `_NET_ACTIVE_WINDOW` request (Xwayland
games on other Wayland desktops too). GNOME and KDE Plasma on Wayland let no program
raise another's native Wayland window: there the palette says so and the overlay only
closes. Windows: `EnumWindows` and `SetForegroundWindow`, attached to the foreground
window's input thread for that call when Windows refuses it. macOS: System Events makes
the game's process frontmost.
- **Screenshots**: what was taken during this session (the screenshot index, with the
  running session counted), shown large with A.
- **Achievements**: unlocked out of total, the game's achievement sets (the base game,
  each DLC) with their progress, what this session unlocked and what is next (furthest
  progress first, then the most common; never from a DLC the player doesn't own).
  Opening the overlay asks the store afresh, at most once a minute per game.
- **Journal**: today's note for the game, written or edited in the usual editor. Typing
  needs the keyboard, so click the overlay first.
- **Controllers**: each connected controller, its family and battery. On Linux a
  Bluetooth controller (its input device on the Bluetooth bus, the address in its
  `uniq`) can be turned off with A pressed twice: BlueZ's `Device1.Disconnect` on the
  system bus, which needs no extra rights. Windows and macOS leave that to their
  Bluetooth settings.

Unlocks the session made are announced one after another in the overlay's corner, with
their picture, when it opens (each once per run of Irori). The wheel and the touchpad
move through the overlay's rows too (sideways only in Screenshots).

### Unlocks over the game

With "Announce new achievements" on (`iroriAchievementNotices`), unlocks show while the
game runs, whether or not the in-game overlay is on. Irori follows the store's own
report where it has one: GOG games tell the Galaxy service Irori hosts (comet) of each
unlock, and Steam writes the game's stats file in `appcache/stats`, which Irori watches.
Nothing is asked in between then. For other games it reads the game's own files every
minute (`iroriFileAchievements`) or asks its store every three minutes, only while the
game runs. On Windows, while GOG Galaxy's own communication service runs it holds port
9977 and comet doesn't start, so GOG games are asked every three minutes.

Each unlock shows as a card in the top right corner of the screen (Settings › General ›
Library, "Show unlocks over the game", `iroriAchievementToast.overGame`), with the
lines chosen there: the game's title, the description, how rare it is, the game's
progress and the points. The overlay's corner notices use the same lines and the same
queue, so an unlock shows once. The card never takes the game's focus: on Wayland
desktops with layer-shell it is a layer surface without keyboard, on X11 an
override-redirect window, on macOS a non-activating panel, on Windows a topmost tool
window. GNOME (no layer-shell) and a game in exclusive fullscreen on Windows can't
have anything above them, and while Irori's own window is in front the card isn't
needed: unlocks are notices there, shown on the desktop while Irori is in the
background.

Shortcuts that work without opening it, also while the game has the window: Guide + RB
(R1) takes a screenshot, Guide + Up/Down change the system's volume by one volume step (5%
unless changed), and Guide + X
still saves a clip of the replay buffer. After Guide + Up/Down the new level shows at the
top of the screen for a second and a half (`iroriOverlay.levelNotice`): a small surface
of its own, a layer surface that never takes the keyboard on Wayland with layer-shell
(nothing shows on GNOME, where only a window that takes the focus could come above the
game) and a pop-up window elsewhere; it exists only while it shows.

Settings › General › In-game overlay also places the panel (centred, or at the left or
right edge, `iroriOverlay.side`), turns the screenshot and volume chords off one by one
(`screenshotChord`, `volumeChords`), sets how far one volume press goes (`volumeStep`,
1–25%, for the panel and the chords), and says what the overlay can do on this computer:
its surface on this desktop, whether the controllers connected are held from the game,
whether a game's own volume can be changed, and its keyboard shortcut.

The surface on Linux. On Wayland desktops with the wlr layer-shell protocol (KDE Plasma, sway,
Hyprland, COSMIC, niri, labwc) the overlay is a layer surface on the overlay layer,
centred on the output, with on-demand keyboard interactivity: it never takes the
keyboard from the game on its own. GNOME has no layer-shell; there the overlay opens as
an ordinary window that takes focus, which GNOME may keep behind a fullscreen game
(windowed or borderless games work). On X11 it is an override-redirect notification
window that stays on top but never gets the keyboard. A game run in nested gamescope on
a desktop is covered like any window; inside gamescope's own session (Steam's Game Mode)
Steam decides what is shown and the overlay is not visible, so use Steam's overlay
there. The surface exists only while the overlay is open: closed, it costs no thread,
timer or CPU.

The controller on Linux. While the overlay is open each controller's event device is opened again
and grabbed (`EVIOCGRAB`), so the game sees none of its presses; a thread reads the
grabbed devices meanwhile and stops when the overlay closes. The grab is let go once no
button is held (at most 0.8 s later), so the game never sees the release of a press it
didn't see, and the kernel lets go by itself if Irori exits. Games that read the
controller through hidraw instead of evdev (Steam Input, SDL's HIDAPI drivers in some
games) still see the presses; the overlay works regardless.

On Linux the sound goes through `pactl` (PulseAudio's, which PipeWire's `pipewire-pulse` answers
too), found on the host inside the Flatpak. A game's streams are those whose process
(`application.process.id`, or `pipewire.sec.pid`) is in the game's process group or
descends from the process Irori started, which covers Wine's and Proton's processes.
Games another program owns (Steam, third-party launchers) have no process group of
Irori's, so only the system volume applies to them.

On Linux screenshots come from the desktop portal's Screenshot interface without its dialog
(KDE Plasma asks once whether Irori may), else from `grim` on wlroots desktops without
the portal. They are saved in the desktop's screenshot folder (Spectacle's choice, else
`Pictures/Screenshots`) as `<game> <date> <time>.png` and announced with a notice. The
overlay closes before its own screenshot is taken. gamescope's session has neither: use
Steam's screenshot there.

Per system (`irori_bigpicture::overlay::support` holds the same table):

| | Linux | macOS | Windows |
| --- | --- | --- | --- |
| Surface | layer-shell surface, else a pop-up window | non-activating panel above fullscreen apps | topmost tool window, shown without activating |
| Over a fullscreen game | yes (GNOME may keep it behind) | yes, in the game's fullscreen Space | borderless and windowed: yes; exclusive fullscreen: no, a notice says so |
| Opens with | Guide | Guide, ⌃⇧O | Guide (not on Xbox pads), Back + Start, Ctrl+Shift+O |
| Controller held from the game | yes (`EVIOCGRAB`) | no: the game sees the presses too | no, but the overlay takes the foreground |
| System volume | default output (`pactl`) | default output (`osascript`) | default output (Core Audio) |
| Game volume | its streams | not available | its audio sessions (Core Audio) |
| Screenshot | portal, else `grim` | `screencapture`, Screen Recording permission | Desktop Duplication of the game's monitor (HDR tone mapped to SDR), else a GDI copy |
| Screenshot key | `irori --screenshot` bound in the desktop (see "Clip and screenshot keys") | ⌃⇧S while a game runs | Ctrl+Shift+S while a game runs |

On macOS the overlay is GPUI's pop-up window: a non-activating `NSPanel` at the pop-up
menu level that joins every Space and may sit over fullscreen apps, so it shows over a
game in its own fullscreen Space without taking it out of it; the game keeps the keyboard
until the panel is clicked. ⌃⇧O is registered with Carbon's `RegisterEventHotKey`, which
needs no Accessibility permission, and only while a game Irori started runs. Holding the
controller from the game would mean seizing its HID device, which also takes it from
Irori's own reader, so the game sees the presses made in the overlay (B both closes it
and presses B in the game). macOS has no per-program volume, so the overlay's game volume
says "Not available on macOS" and only the system volume changes. Screenshots run
`screencapture -x -m` (the main display); the first one asks for the Screen Recording
permission, and until it is granted a screenshot fails with a notice saying where to
allow it (without it macOS would return only the desktop). On macOS 26 and later a
controller's Home button may also open the system's own game overlay.

On Windows the overlay is GPUI's pop-up window: a topmost tool window shown without
activating, which the desktop composes over windowed and borderless fullscreen games;
clicking it gives it the keyboard. A Direct3D game in exclusive fullscreen owns the
display and can't be covered (a window coming up could even take it out of fullscreen):
when Windows reports one (`SHQueryUserNotificationState`), the overlay doesn't open and a
notice asks to switch the game to borderless. Windows keeps the Xbox controller's Guide
button for the Xbox Game Bar and neither XInput nor Windows.Gaming.Input reports it to
other programs, so with Xbox pads use Ctrl+Shift+O (`RegisterHotKey`, registered only
while a game Irori started runs); PlayStation and other pads read as raw controllers may
report their Guide button. Windows.Gaming.Input also says nothing to a program in the
background, so while a game Irori started runs (and the overlay is on) a thread reads
XInput, which answers whichever window is in front, for Back + Start (View + Menu)
pressed together, which opens and closes the overlay (`iroriOverlay.backStart`); it
reads every 50 ms while a controller is connected, every second while none is, and waits
without reading when no game runs. There is no supported way to hold an XInput or
Windows.Gaming.Input controller from a game, so the overlay takes the foreground from the
game when it opens (`SetForegroundWindow`, attached to the game's input thread for that
one call when Windows refuses) and gives it back when it closes, unless the user moved to
another program meanwhile: SDL, Unity and Unreal games stop reading the controller in the
background, so they don't see the presses made in the overlay; games that read XInput
regardless still do. Volumes
are Core Audio's: the system volume is the default output's endpoint volume, and the
game's are its audio sessions (as in the volume mixer) on every active output, matched to
the process Irori started and its descendants started since the session began (Windows
reuses process ids and has no process groups). Screenshots read the monitor of the
foreground window through DXGI Desktop Duplication into `Videos\Captures`, next to the
Game Bar's: what the compositor shows, flip-model and most fullscreen games included. On
an HDR display the picture is asked for in half floats (scRGB) and tone mapped to SDR at
the display's SDR content brightness (`DISPLAYCONFIG_SDR_WHITE_LEVEL`): up to 80 % of
SDR white nothing changes, brighter highlights roll off so the brightest lands on white
(`irori_services::capture::tone_map_scrgb`, pure and tested). Where duplication isn't
available (a remote session, a rotated display, a driver that refuses) GDI copies the
desktop instead, and a game in exclusive fullscreen may come out black there.

The screenshot key, Ctrl+Shift+S on Windows and ⌃⇧S on macOS
(`iroriOverlay.screenshotKey`, on by default), is registered like the overlay's
shortcut, only while a game Irori started runs, and works with the overlay off; it
takes the same screenshot as the overlay's row and Guide + RB. Linux binds
`irori --screenshot` in the desktop instead.

### Frame rate limit and MangoHud

A game's frame limit is Heroic's "Limit frame rate" and its value (`enableDXVKFpsLimit`,
`DXVKFpsCap`), so a cap imported from Heroic stays. On Linux one limiter applies it per
launch (`iroriFpsLimiter`, `irori_runtime::frame_limit`): Automatic picks gamescope when
the game runs in it (its `-r`, unless gamescope's own limit is set), else MangoHud when it
shows, else DXVK (`DXVK_FRAME_RATE`) for a Windows game, else MangoHud loaded hidden, the
only limiter a native game has; a limiter chosen that can't apply falls back to
Automatic. The other limiters stay off, so one limit never goes through two. On Windows
and macOS DXVK is the only limiter.

A game launched with MangoHud gets a configuration file of its own for the session,
`<state>/mangohud/<runner>-<app>.conf`, named by `MANGOHUD_CONFIGFILE`: the user's own
configuration (their `MANGOHUD_CONFIGFILE`, else `MangoHud/MangoHud.conf` in the
configuration folder; per-program files aren't read) and then Irori's `fps_limit` and
`no_display` (plus `# irori-source:` when seeded from Irori's managed config). MangoHud watches that
file, so both the in-game overlay's "Show MangoHud" and "Frame rate limit" rows and live edits in
Settings -> In-game stats change it while the game runs; the file and `<data>/mangohud/<scope>_presets.conf`
are rewritten in place (MangoHud watches the config file itself) and the session file is removed when
the session ends. "Start MangoHud hidden" (`iroriMangohudHidden`) loads it without drawing until the
overlay shows it. The limit row shows only while MangoHud is the session's limiter or nothing limits
it. A `MANGOHUD_CONFIG` variable without `read_cfg` keeps MangoHud from reading any file: then the
limit and the hidden start go into that variable and can't change during play, and the overlay offers
no MangoHud rows. In a sandboxed game or Flatpak emulator both the session file's folder and the
presets folder are bound read-only. Outside gamescope and Flatpak emulators, Linux launches wrap
both native and Wine/Proton games with `mangohud --dlsym` by default when the `mangohud` binary is
installed (covering OpenGL alongside Vulkan, DXVK and VKD3D), falling back to `MANGOHUD=1` when only
the Vulkan implicit layer is present or when a game opts out of the OpenGL wrapper in its Appearance
tab. Games Steam starts aren't covered by the Big Picture overlay,
but Steam games launched with Irori's copyable Launch Options (`MANGOHUD_CONFIGFILE`,
`MANGOHUD_PRESETSFILE`, and `mangohud --dlsym %command%`) reload edits and cycle Irori's presets live.
