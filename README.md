# Qrec

**Qrec** (_Quick Recording_, rhymes with Shrek) is a screen and camera
recorder for Linux, built for one loop: **press R, talk, press R, repeat**.
Every take lands on a magnetic timeline, so when you stop recording the
video is already mostly edited: trim, split, reorder, autocut the silences,
export.

_Ogres have layers. So do your recordings._

![The Qrec window: the live canvas with a screen and a camera layer, the onion layers panel and the timeline of takes](design/screens/S02-live-idle.png)

Qrec runs on Linux, under Wayland (screens through the desktop portal) or
X11 (screens through `ximagesrc`), with cameras, microphones and system
audio through GStreamer. The window and the `qrec` command line drive the
same project, so you can record from a global shortcut, edit in the window,
or let a script or an LLM agent do either. Only niri has been tested on a
real session: see [Supported setups](#supported-setups).

## How it works

### 1. Set up the scene once

A project is a plain folder. Add **layers** (screens and cameras, stacked
like an onion: drag the camera into a corner, crop it, resize it) and
**audio tracks** (mics, system audio) with their gain and sync offset.
Every new take records this scene, and each layer goes to its own file.

![Editing a layer on the canvas: the camera selected with handles, its position, size, crop and opacity in the inspector](design/screens/S13-layer-editing.png)

### 2. Press R, talk, press R

`R` starts a take (after an optional countdown) and stops it; the take is
appended to the end of the timeline while you watch it grow. Didn't like
it? `D` discards the last take (undoable). The same works from any app
with a global key bind (`qrec record toggle`).

![Recording: the REC badge and timer on the canvas, take 10 growing at the end of the timeline](design/screens/S04-recording.png)

### 3. Edit on the magnetic timeline

Takes land as clips on a timeline with no gaps: trim an edge, split at
the playhead, drag to reorder, and the rest closes up. **Live** shows what
the cameras see now; **Program** shows the edit. Thumbnails and waveforms
are per layer and track, and everything is undoable, even after a restart.

![Trimming a clip's start with the frame readout, in the Program view](design/screens/S10-trimming.png)

**Autocut** finds the silences on a chosen track and previews what it
would remove before you apply it; removed media comes back by dragging a
clip edge out.

![The autocut panel previewing four silences to remove, marked on the timeline](design/screens/S12-autocut-preview.png)

### 4. Export while you keep editing

Export renders the timeline as it was when you started (MP4 or WebM,
H.264, VP9 or AV1) into `exports/`, never over an earlier file, and you
can keep editing meanwhile. `P` saves the current frame as a PNG.

![An export running at 42 % in the export panel while the timeline stays editable](design/screens/S15b-export-running.png)

### Keyboard first, and themed

Every action has a key (the hint bar shows the ones that apply now,
`?` lists them all, `Ctrl+K` searches every command), and the four themes
share one layout: Swamp Night, Swamp Day, Dragon's Keep and Ogre Mode.

![Settings › Appearance with the four theme cards](design/screens/S21-settings-appearance.png)

_The screenshots are the approved designs (`design/screens/`; the boards in
`design/boards/` hold them as HTML). The GUI tests compare the running window against
these frames (docs/GUI.md G§7.2)._

## Documentation

- `SPEC.md` — the product spec (what Qrec does and why).
- `docs/ARCHITECTURE.md` — the engineering contract (types, protocols, rules).
- `docs/GUI.md` — the window's plan: its architecture, work packages and tests.
- `docs/RECORDING.md` — capture lessons from the earlier `qrec-tui`.
- `docs/RELEASING.md` — how a release is made and its packages published.
- `packaging/README.md` — the packages: how each is built, tested and checked in CI.
- `design/README.md` — the designs (htmlboard boards in `design/boards/`) and the product owner's decisions.

## Supported setups

Qrec needs Linux with GTK 4.22 and libadwaita 1.9 or newer, GStreamer 1.24
or newer and ffmpeg. The AppImage brings all of that along, so it runs on
any x86_64 distribution whatever its GTK. The .deb (Ubuntu 26.04 and
newer, Debian testing) and the AUR packages (Arch Linux) take them from the
distribution, as a build from source on Arch, Debian testing or Ubuntu
26.04 does, and the Nix flake from nixpkgs (Install, below). There is no
Flatpak yet. Only niri has been tested on a real session. "Expected to
work" means the loop should (record a screen and a mic, edit, export), but
nobody has tried it there yet.

| Desktop | Screens through | State |
| --- | --- | --- |
| niri (Wayland) | the desktop portal, `xdg-desktop-portal-gnome` | Tested on a real session (the dev machine, below) |
| GNOME (Wayland) | the desktop portal, `xdg-desktop-portal-gnome` | Expected to work, untested |
| KDE Plasma (Wayland) | the desktop portal, `xdg-desktop-portal-kde` | Expected to work, untested |
| sway, river, labwc (wlroots) | the desktop portal, `xdg-desktop-portal-wlr` with a screen chooser | Expected to work, untested |
| Hyprland | the desktop portal, `xdg-desktop-portal-hyprland` | Expected to work, untested |
| X11 (any desktop or window manager) | `ximagesrc`, no portal | Tested on a private Xvfb only |
| Windows, macOS | — | Not supported in v1 |

`qrec doctor` checks the machine it runs on. It starts with the session it
found (`Session: Wayland (niri) · screens: portal`), and for what is missing
it gives this distribution's install command (apt, dnf, pacman or zypper;
`nix develop` in the dev shell) and the portal setup this desktop needs: on
wlroots compositors a screen chooser and `XDPW_PERSIST_MODE=permanent`, so
the screen choice is remembered; on Hyprland, the restore-token box in its
picker. From the AppImage it names the AppImage, and gives install commands
only for the system's parts: the AppImage bundles the rest. A GPU whose
render node Qrec can't open (a container that didn't get it, permissions)
is said so, not blamed on a missing driver. Under the VA-API device it
lists what Qrec changed in the GPU environment when it started (GPU note,
below). Only what the app itself needs blocks the window; anything else
turns one feature off ("Screen capture is off: …"), and the rest works.

### On X11

- The window opens on X11 when the session has no Wayland display.
  `GDK_BACKEND` only counts when the display it names is there.
- Screens are the X server's RandR monitors (`qrec sources list`). There is
  no screen picker: adding a screen layer is the consent, as with OBS and
  ffmpeg, and the window's REC badge shows while a take records.
- A monitor that is unplugged, moved or resized mid-take loses its layer,
  as an unplugged camera does (SPEC §16).
- Copy image goes through the X clipboard. After Qrec quits, the image stays
  there only if a clipboard manager took it.
- Global shortcuts go in your window manager's config (i3's `bindsym`) or
  your desktop's keyboard settings; `qrec doctor` prints them.
- Under XWayland (a Wayland session that also sets `DISPLAY`), screens still
  go through the portal: XWayland only shows X windows.

## Install

Qrec comes as:

- an AppImage, one file for any x86_64 distribution;
- a .deb for Ubuntu 26.04 and newer and Debian testing;
- two packages in the AUR for Arch Linux, `qrec` and `qrec-git`;
- a Nix flake;
- its source, which builds on Arch, Debian testing and Ubuntu 26.04
  (Build and run, below).

The AppImage, the .deb and the source tarball are on each release's page.
What changed in each release is in `CHANGELOG.md`, and how each package is
made and tested is in `packaging/README.md`.

### The AppImage

Download `Qrec-0.3.0-x86_64.AppImage` from the
[latest release](https://github.com/luizcarlos1405/qrec/releases/latest).
It's one file for x86_64 Linux, whatever the distribution's GTK (Ubuntu
24.04, Debian 13, Fedora and Arch were tried). It bundles GTK, GStreamer,
ffmpeg, Mesa and the VA-API drivers, and takes from the system only the
session (the display, the desktop portal, PipeWire or PulseAudio) and the
GPU's kernel driver.

```sh
chmod +x Qrec-0.3.0-x86_64.AppImage
./Qrec-0.3.0-x86_64.AppImage              # the window
./Qrec-0.3.0-x86_64.AppImage doctor       # any qrec command: the AppImage is qrec
```

It needs neither FUSE nor root: without FUSE it extracts itself to `/tmp`
and runs from there. Its `qrec doctor` names the AppImage and gives install
hints only for the system's parts, and the global shortcuts it and the
cheat sheet give run the AppImage's path, so bind them again if you move the
file. Without a GPU it can use (a VM without 3D acceleration, a container),
the window draws with Cairo. On NixOS with `programs.appimage.binfmt`, it runs
through `appimage-run`, which unpacks it into `~/.cache/appimage-run` the
first time; the flake below is NixOS's own way.

`packaging/appimage/build.sh` builds the AppImage from source in docker
(`packaging/appimage/README.md`).

### The .deb, on Ubuntu and Debian

On Ubuntu 26.04 and newer and Debian testing, download
`qrec_0.3.0-1_amd64.deb` from the
[latest release](https://github.com/luizcarlos1405/qrec/releases/latest)
and install it with apt, which installs what it depends on:

```sh
sudo apt install ./qrec_0.3.0-1_amd64.deb
```

It is Qrec built against the distribution's GTK, libadwaita, GStreamer and
GES, and it runs with the distribution's ffmpeg, GStreamer plugins and
`pactl`. apt also installs what it recommends: Intel's VA-API drivers,
`wl-clipboard` and `xdg-desktop-portal`. The desktop's ScreenCast backend
comes with the desktop (Supported setups, above), and `qrec doctor` names
it when it is missing. On Ubuntu, most of what it depends on is in
universe, which Ubuntu turns on by default. Use apt (or a software center
that installs dependencies), not `dpkg -i`, which installs none. There is
no apt repository: to update, install the next release's .deb the same
way. `sudo apt remove qrec` removes it and leaves your projects, settings
and logs. Ubuntu 24.04 and Debian 13 have an older GTK: use the AppImage
there. `packaging/deb/build.sh` builds the .deb from the release's source
tarball in docker (`packaging/deb/README.md`).

### The AUR, on Arch Linux

Two packages in the Arch User Repository build Qrec on your machine
against Arch's GTK, libadwaita, GStreamer and GES, and Qrec runs with
Arch's ffmpeg, GStreamer plugins and `pactl`:

- `qrec`, the latest release, from its source tarball (the one in "From
  source", below);
- `qrec-git`, the tip of `main`, from this repository's git.

With an AUR helper, or with makepkg:

```sh
paru -S qrec                     # or yay -S qrec; qrec-git for main
git clone https://aur.archlinux.org/qrec.git && cd qrec && makepkg -si
```

The build takes about 7 minutes on 3 CPUs, 4 of them for the core's tests
(`makepkg --nocheck` skips them), and needs Arch's Rust (about 600 MiB),
which `makepkg -s` installs. Its optional dependencies are the desktop's
ScreenCast backend (`xdg-desktop-portal-gnome`, `-kde`, `-wlr` or
`-hyprland`: Supported setups, above), `pipewire-pulse` for the mics and
system audio, Intel's VA-API drivers (`intel-media-driver`, or
`libva-intel-driver` before Broadwell; AMD's comes with Mesa) and
`wl-clipboard`. A desktop usually has the first two, and `qrec doctor`
names what is missing. `packaging/aur/README.md` says how the packages are
built, tested and published.

### With Nix

With Nix (flakes enabled), Qrec runs and installs straight from this
repository:

```sh
nix run github:luizcarlos1405/qrec                # try it
nix profile install github:luizcarlos1405/qrec    # install it, with its desktop entry and icons
```

That's `main` as it is now; `github:luizcarlos1405/qrec/v0.3.0` is a
release. In a NixOS configuration that is a flake, add the input
`qrec.url = "github:luizcarlos1405/qrec/v0.3.0";` and put
`inputs.qrec.packages.${pkgs.stdenv.hostPlatform.system}.default` in
`environment.systemPackages`.

On NixOS the window draws with the system's Mesa (`/run/opengl-driver`),
which your configuration's nixpkgs builds. When that nixpkgs is newer than
the one in Qrec's `flake.lock`, its Mesa can need a newer glibc than
Qrec's (in December 2026, the system's Mesa 26.3.2 was built on glibc 2.44,
and Qrec's lock had glibc 2.42). The window then can't load it and draws in
software: the `renderer:` line of its log says Cairo, as does the
`Renderer:` line of Copy report on the missing-dependencies page. Build
Qrec with your system's nixpkgs instead, by adding
`inputs.qrec.inputs.nixpkgs.follows = "nixpkgs";` to your flake; that
nixpkgs needs what Qrec builds with (Rust 1.92, GTK 4.22, libadwaita 1.9
and GStreamer 1.24, or newer).

Nix builds Qrec itself, which takes a few minutes; GTK, GStreamer and ffmpeg
come prebuilt from cache.nixos.org (about 1.4 GiB the first time). Outside
NixOS, Nix-built apps usually can't load the system's GPU drivers, so expect
the window to draw in software and recordings to use x264 instead of VA-API
(`qrec doctor` says which). That much was tried in an Ubuntu 24.04 container
that had the Nix store and no GPU driver: the doctor, a take, an MP4 export
and the window all worked. nixGL may give it the system's OpenGL (not
tried). The AppImage brings Mesa and its VA-API drivers, so it uses Intel
and AMD GPUs.

## Build and run

Qrec builds in the Nix dev shell, as it is developed, or with the
distribution's packages on Arch, Debian testing or Ubuntu 26.04.

### In the Nix dev shell

Everything comes from the Nix flake, nothing from the system (on the dev
machine, GStreamer, GTK and Rust aren't installed system-wide):

```sh
nix develop            # or: direnv allow
cargo build            # target/debug/qrec
nix build              # the packaged, wrapped binary in ./result/bin/qrec
nix run . -- --help
```

### From source on Arch, Debian testing or Ubuntu 26.04

These distributions have what Qrec builds with: Rust 1.92, GTK 4.22,
libadwaita 1.9 and GStreamer 1.24, or newer. On older releases,
`cargo build` stops at pkg-config's version check: use the AppImage there.
The lists below are the files in `packaging/distros/`, which note what a
package is for where its name doesn't say.

On Arch Linux, whose packages carry their headers (so the libraries are in
both lists):

```sh
# to build
sudo pacman -S --needed base-devel rust glib2 gtk4 libadwaita gstreamer \
  gst-plugins-base-libs gst-editing-services
# to run
sudo pacman -S --needed libadwaita gst-editing-services gst-plugins-base-libs \
  gst-plugins-good gst-plugins-bad-libs gst-plugins-ugly gst-libav \
  gst-plugin-gtk4 gst-plugin-pipewire gst-plugin-va ffmpeg libpulse \
  wl-clipboard xdg-desktop-portal
```

On Debian testing or Ubuntu 26.04 (on Ubuntu, several are in universe):

```sh
# to build (removable once Qrec is built)
sudo apt install cargo rustc pkgconf libglib2.0-dev-bin libgtk-4-dev \
  libadwaita-1-dev libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev \
  libges-1.0-dev
# to run
sudo apt install libadwaita-1-0 libges-1.0-0 gstreamer1.0-plugins-base \
  gstreamer1.0-plugins-good gstreamer1.0-plugins-bad gstreamer1.0-plugins-ugly \
  gstreamer1.0-libav gstreamer1.0-gtk4 gstreamer1.0-pipewire ffmpeg \
  pulseaudio-utils wl-clipboard xdg-desktop-portal
```

Then, in this checkout, build Qrec, install it under `/usr/local` and let
it check the machine:

```sh
cargo build --release --locked
sudo install -Dm755 target/release/qrec /usr/local/bin/qrec
sudo sh data/install.sh /usr/local   # the desktop entry, icons, the GUI's fonts, licenses
qrec doctor                          # checks every dependency, names what is missing
```

- Rust from rustup works too: on Arch, leave `rust` out; on Debian and
  Ubuntu, put `build-essential` (the C linker) in place of `cargo rustc`.
- A release's source tarball, `qrec-0.3.0-vendored.tar.xz` next to the
  AppImage, holds every crate Qrec builds with: in its folder,
  `cargo build --frozen --release` downloads nothing, and the rest is as
  above (`packaging/README.md`). The .deb and the AUR's `qrec` build from
  it.
- For yourself alone, without sudo: `install -Dm755 target/release/qrec
  ~/.local/bin/qrec` and `sh data/install.sh ~/.local`. The launcher's
  entry runs `qrec` from `PATH`, so `~/.local/bin` must be on your
  session's `PATH`.
- The window looks for its fonts in `share/qrec/fonts` next to the `bin/`
  that holds the binary (for a symlink, the file it points to), so install
  both under one prefix. To run `target/release/qrec` where it is:
  `QREC_FONT_DIR=$PWD/data/fonts target/release/qrec`. Without them it
  draws with fallback fonts.
- To uninstall, delete `bin/qrec` and the files `data/install.sh` lists at
  its top, under the same prefix.
- What some of the run lists' packages are for:
  - libadwaita and GES (gst-editing-services, libges-1.0-0) are libraries
    Qrec links: the run list names them so that it holds every library
    Qrec needs without the build list.
  - x264enc (the -ugly plugins) records on the CPU. GStreamer's VA plugin
    records with an Intel or AMD GPU, given the GPU's VA-API driver:
    intel-media-driver or mesa on Arch, intel-media-va-driver or
    mesa-va-drivers on Debian and Ubuntu (`qrec doctor` says which encoder
    records). The VA plugin is gst-plugin-va on Arch, in
    gstreamer1.0-plugins-bad on Debian, and on Ubuntu in
    gstreamer1.0-plugins-extra, which -bad pulls in. Arch's gst-plugins-bad
    isn't listed: its openh264enc records only where x264enc is missing.
  - gst-libav's avdec_h264 lets the editor play the takes.
  - `pactl` (libpulse on Arch, pulseaudio-utils on Debian and Ubuntu)
    lists the mics and system audio of the desktop's sound server
    (PipeWire's pipewire-pulse, or PulseAudio).
  - `wl-copy` (wl-clipboard) keeps a copied frame on the clipboard after
    Qrec quits.
  - Screens on Wayland come through xdg-desktop-portal, PipeWire and the
    desktop's ScreenCast backend (Supported setups, above), which
    `qrec doctor` names. The doctor asks the portal for its version with
    `busctl` (systemd's, on desktops with systemd) or else `gdbus` (glib2
    on Arch, libglib2.0-bin on Debian and Ubuntu).

## The window

`qrec` with no command opens the project in the current folder. Anywhere
else it shows the project picker: recent projects, open a folder, or make a
new one. Turn on `projects.open_last` to go straight to the last project
instead. `qrec --project DIR` opens that folder (an empty one becomes a
project named after it) and `qrec --pick` always shows the picker.
While the window is open, `qrec …` from a terminal or a global shortcut
talks to it instead of starting a host of its own, and both change the
project through the same commands.

```sh
nix run . -- --project ~/videos/my-video    # the packaged build
cargo run -- --project ~/videos/my-video    # the dev build (inside nix develop)
QREC_CAPTURE_BACKEND=fake cargo run -- --project tmp/try   # test patterns, no devices
```

The .deb, the AUR packages, the Nix package (`nix profile install .`) and
`data/install.sh` install `share/applications/com.rsensato.qrec.desktop`
and the hicolor icons, so an installed Qrec is in the app launcher.
A launcher starts Qrec in `$HOME`, which isn't a project, so it shows the
project picker (or opens the last project, with `projects.open_last`), on
Wayland and X11 alike.

## Quick start (CLI)

```sh
qrec create ./my-video && cd my-video
# a bare name goes in a project folder: qrec folders add videos ~/Videos, then
# qrec create my-video (the default folder) or qrec create my-video --in videos
qrec sources list                    # screens, cameras, mics, system-audio monitors
qrec scene layer add screen --output DP-4
qrec scene layer add camera --device /dev/video0
qrec scene audio add mic
qrec scene audio add system

qrec record start                    # on Wayland, the portal's picker asks once per screen
qrec record stop                     # the take is probed and appended to the timeline
qrec take discard-last               # didn't like it? (undoable)

qrec clip list
qrec clip split c7f3 --at 13.7s
qrec autocut --dry-run               # see what would be cut
qrec autocut
qrec undo
qrec export                          # exports/<name>-YYYYMMDD-HHMMSS.mp4
qrec frame save --at 00:00:42:10     # frames/<name>-<take>-<HHMMSSFF>.png
```

Times accept frames (`412f`), seconds (`13.7s`) and timecodes
(`00:00:13:21`, `00:00:13.700`). Destructive commands (`take purge`,
`history clear`, overwriting an export) need `--yes`. Run `qrec --help` or
`qrec <command> --help` for everything.

### Global shortcuts

Qrec grabs no keys of its own: your desktop runs `qrec record toggle`,
`qrec record start --over-selection` and `qrec take discard-last` from
Mod+Shift+R, O and D, so you can record from any app. `qrec doctor` prints
how to bind them on the desktop it runs on, and the cheat sheet (`?`) shows
the same with a Copy snippet button. From the AppImage, the commands run the
AppImage's path instead of `qrec`:

| Desktop | Where they go |
| --- | --- |
| niri | `~/.config/niri/config.kdl` (below) |
| sway | `~/.config/sway/config`: `bindsym $mod+Shift+r exec qrec record toggle`, … |
| i3 | `~/.config/i3/config`: the same with `--no-startup-id`, after removing i3's default `$mod+Shift+r` restart bind |
| Hyprland | `~/.config/hypr/hyprland.conf`: `bind = SUPER SHIFT, R, exec, qrec record toggle`, … |
| river | `~/.config/river/init`: `riverctl map normal Super+Shift R spawn 'qrec record toggle'`, … |
| GNOME | GNOME Settings › Keyboard › View and Customize Shortcuts › Custom Shortcuts, one each |
| KDE Plasma | System Settings › Keyboard › Shortcuts › Add New › Command or Script…, one each, with Meta |
| anything else | its keyboard settings: the three commands with Super+Shift+R, O and D |

On niri:

```kdl
binds {
    Mod+Shift+R { spawn "qrec" "record" "toggle"; }
    Mod+Shift+O { spawn "qrec" "record" "start" "--over-selection"; }
    Mod+Shift+D { spawn "qrec" "take" "discard-last"; }
}
```

Global shortcuts run in `$HOME`; the CLI then finds the single running
Qrec (a headless recording host or the window). With nothing running
yet, `$HOME` isn't a project ("Not my swamp"): either start the first take
from the project folder, or name the project in the shortcut's command:
`qrec --project /home/me/videos/my-video record toggle` (on niri,
`"qrec" "--project" "/home/me/videos/my-video" "record" "toggle"`).

### For LLM agents

`qrec agent-guide` prints a concise guide. Every command takes `--json` and
prints exactly one `{"ok":…}` object; exit codes are 0 ok, 1 error,
2 usage, 3 not a project, 4 confirmation required, 5 missing dependency,
6 busy, 7 not found, 130 interrupted. `qrec schema` prints the JSON Schema
of `qrec.json`.

## Project folder

```
my-video/
├── qrec.json        # the project (source of truth, hand-editable)
├── takes/take-0001/ # one file per layer and track + recorder.log; never modified
├── exports/         # never overwritten
├── frames/
└── .qrec/           # lock, history, UI state, caches, logs
```

## Status

| Milestone (SPEC §18) | State |
| --- | --- |
| M1 Core + CLI | Done: project model, folder rule, every timeline operation, undo/redo with persistent history, autocut, export (MP4/WebM, VP9/AV1), frame save, `--json` |
| M2 Capture engine + hosts | Done: GStreamer engine (screens through the portal, cameras, mics, system audio), fake backend, headless host, IPC, locking, crash recovery, `doctor` |
| M0 Spikes | Export ↔ GES parity verified (per-layer SSIM ≥ 0.986, exact frames). Portal restore tokens, screen/system-audio sync and a 10-minute take verified on real hardware; the camera clap test needs a person (below) |
| M3 Design | Swamp Night vertical slice in `design/qrec.pen`, **approved** 2026-10-15 (contrast decisions in DESIGN.md) |
| M4 GUI | Done: the approved slice (S01–S18b) in GTK4/libadwaita: header, stage and canvas, timeline, onion layers panel, bin, export, toasts, modals and Settings › Project, with the adaptive layouts and the end-to-end smoke; the product owner left the review's calls to engineering (docs/GUI.md G§0). A pause shows the frame it parks at, and a CLI or agent seek lands while the window plays. The drafted screens came in M5 (below) |
| M5 Polish | Done: every drafted screen as drawn (2026-10-17 export): the blocking pages (S23, X1, X2, X3, and the undrawn ones in their shapes but two rare error pages, a folder Qrec can't read and a host that failed, which keep the interim layout), the command palette and the cheat sheet, Settings › Appearance, Keyboard, Recording and Autocut (edits keep `config.toml`'s and `keys.toml`'s comments; a conflicting key runs neither binding), a refused screen on the stage (S24) and S25's toasts in the frame's words, each triggered for real; every icon is the frames' Lucide icon and the art and app icon the pen's. Themes as tokens, proved on the main screens and holding AA contrast; `qrec config set theme`, `ui.scale`, `ui.reduced_motion` and `keys.toml` apply to an open window; screen readers hear the record loop, the toasts and the export's end, and the keyboard reaches every control in BRIEF's order; every screen is checked at 1.5× and 2× and with reduced motion; `nix build` installs a desktop entry and the app icon; the window's main loop holds 50 ms on GL. Each screen is shot next to its frame, the departures listed (docs/GUI.md G§7.2) |

## Development

```sh
cargo test --workspace                               # ~1,900 tests; CLI tests spawn ffmpeg
cargo nextest run --workspace                        # the same but the doc-tests, a process each, ~2x faster
cargo clippy --workspace --all-targets -- -D warnings
cargo check -p qrec-core                             # the pure core on its own
QREC_CAPTURE_BACKEND=fake qrec record start          # record test patterns, no devices
packaging/distros/check.sh ubuntu:26.04              # the source build, tested in docker (packaging/distros/)
```

The packages' own build and test scripts (the AppImage's, the .deb's and
the AUR's, each in docker) are listed in `packaging/README.md`, and
`docs/RELEASING.md` is how a release is made.

The window's tests are ignored by default: each `crates/qrec/tests/gui_*.rs`
suite runs the window in a nested headless sway (`gui_x11` on a private
Xvfb with no window manager), never on your desktop, with the fake capture
backend. Screenshots and logs go to `tmp/gui-shots/<area>/` (docs/GUI.md
G§8.4):

```sh
scripts/check-quick                  # fmt, clippy, the changed crates' tests and areas' suites
scripts/check-quick gui_stage gui_panel   # named suites (`all`: every one)
scripts/check-full                   # the milestone gate; summary in tmp/check-full/<date>/
cargo nextest run -p qrec --run-ignored only --test gui_smoke   # the end-to-end smoke (G§8.5)
QREC_TEST_WLR=gles2 cargo nextest run -p qrec --run-ignored only --test gui_smoke
QREC_TEST_SCALE=2 cargo test -p qrec --test gui_stage -- --ignored  # libtest works too
nix build && cargo test -p qrec --test gui_smoke packaged -- --ignored   # the package in nested sway
cargo nextest run -p qrec --run-ignored only --test gui_x11     # the window on X11 (a private Xvfb)
cargo nextest run -p qrec --run-ignored only --test x11         # X11 screens, doctor and takes, real backend
```

Several cases run at once, each with its own compositor; the
timing-sensitive ones run alone (`Options::exclusive`, G§8.4).

The compositor renders with pixman by default (software: nothing opens a
GPU node). `QREC_TEST_WLR=gles2` uses GL on the first Intel or AMD render
node, never NVIDIA's (on the Xvfb, GL on llvmpipe), with the dev shell's
own Mesa whatever the system's is (G§8.4), and `QREC_TEST_SCALE`
sets the output's scale (1 or 2 on X11). The X11 cases start their own Xvfb
(`-displayfd`, a display from 64 on) and never touch yours. With
`QREC_GUI_PROBE=1` the window logs every main-loop stall over 50 ms and
what was running (the smoke runs with it).

The crates follow FCIS: `qrec-core` is pure (no I/O, clocks or
randomness; enforced by clippy), `qrec-shell` runs the effects, `qrec-cli`
maps arguments to commands, and `qrec` wires them. See `CLAUDE.md` for the
rules every change follows.

### GPU note

On machines with an NVIDIA GPU, the NVIDIA VA/CUDA drivers can hang when
probed. Qrec pins VA-API to the configured (or first Intel/AMD) render
node, sets `LIBVA_DRIVER_NAME` before any thread starts, keeps GES in
software, and keeps GStreamer's GPU-probing plugins (nvcodec, qsv, msdk,
hip, vaapi and vulkan) out of its plugin scan, whichever package installed
them.

Where a distribution's packages installed them, GStreamer scans a copy of
their plugin folder without them, a folder of links in `~/.cache/qrec`,
and a running Qrec loads its plugins through it. If you clear `~/.cache`
while Qrec runs, restart Qrec: until then a recording or an export can
fail with a missing GStreamer element.

The window's log says how it draws once it is up (`renderer: GL (EGL,
OpenGL 4.6): <GPU>; <vendor>; <version>`, or `Cairo (<why>)`), and so does
Copy report on the missing-dependencies page. Next to an NVIDIA GPU that
drives no screen, such as a laptop's offload GPU, Qrec keeps the window's
EGL and every Qrec process's Vulkan on the Intel or AMD GPU's drivers.
When a screen is plugged into the NVIDIA GPU, or it is the GPU the
computer boots on, Qrec doesn't, so EGL and Vulkan can use NVIDIA's
drivers, and the log says so ("NVIDIA drives a screen"). Qrec tells this
from sysfs alone, which doesn't show an X11 session with PRIME output
(NVIDIA renders the desktop shown on the Intel or AMD GPU's screens): Mesa
can only draw in software there, and the log and Copy report warn that the
window draws in software (llvmpipe or softpipe). Start Qrec with
`__EGL_VENDOR_LIBRARY_FILENAMES` set to NVIDIA's EGL vendor file
(`10_nvidia.json`, in glvnd's `egl_vendor.d` folder): Qrec leaves a value
you set alone.

## Manual checks on niri

The automated tests use the fake backend, or the real one on a private Xvfb
(X11). These need a real session on real hardware, and they have only been
run on niri: the results are from the dev machine (niri, PipeWire 1.6.6,
GStreamer 1.26, 2026-10-15). They came before Wayland screens took their
geometry from xdg-output and before the portal's streams were matched by
mapping id first; on niri neither should change anything, which check 1 with
two monitors would confirm.

1. **Portal restore tokens (M0a):** `qrec scene layer add screen --output <name>`,
   `qrec record start`, pick the monitor in the portal dialog, stop. Repeat
   `record start` — no dialog should appear. Then try it from a niri bind
   (headless host) and after a reboot.
   *Result:* the second take started in ~0.75 s with no dialog. The niri bind
   and reboot cases are still to try.
2. **A/V sync (M0b):** two screens + camera + mic + system audio; clap on
   camera; export and check the clap's audio and video land on the same frame.
   Adjust per-track `qrec scene audio set A1 --sync-offset-ms N` if not.
   *Result:* screen vs system audio, measured with a flash+beep clip played
   by `ffplay`: a constant offset within each playback (audio 42–52 ms
   ahead in a screen + system take, 75 ms with camera and mic running too),
   no drift within a run. The offset includes the player's own output
   latency, so it isn't Qrec's. The clap test (camera + mic) still needs a
   person.
3. **Long take:** a 10-minute take, then `qrec export`; check duration and sync.
   *Result:* screen + camera + mic + system audio for 10 min 0.8 s: take
   `ok`, 18,024 frames (exact), every file to the end (screen 600.80 s,
   camera 600.27 s after a 0.53 s start, both audio tracks 600.77 s), the
   stop immediate, the export 18,024 frames with 600.8 s of audio. The
   flash runs at the start and the end measured 75 and 143 ms; each run is
   a separate player launch on a sink whose latency PipeWire changed in
   between, so this can't separate drift from playback latency. The stream
   lengths match the clock within 30 ms over 600 s.
4. `qrec doctor` on the machine reports every dependency and the VA node.
   *Result:* every check passes (VA on `renderD129`).

A still screen used to stop the screen stream for good (PipeWire 1.6's
`pipewiresrc` keepalive) and broke long takes; see A§8.11 "Still screens".
A camera that hangs mid-take is now lost after 3 s instead (SPEC §16).

## License

Qrec is free software under the GNU General Public License, version 3 or
(at your option) any later version (`LICENSE`), © 2026 RSensato. Releases
up to 0.2.1 were under the MIT license. The fonts and icons it ships are
under their own licenses (`THIRD-PARTY.md`): the GUI's three fonts under
the SIL Open Font License 1.1, and its Lucide icons under the ISC license,
and MIT for those derived from Feather. So a package's license metadata
reads `GPL-3.0-or-later AND OFL-1.1 AND ISC AND MIT`, and every package
carries their texts (the .deb in its copyright file). The binary also
holds the Rust crates it is built from, each under its own license, MIT or
Apache-2.0 for most: no binary package carries their notices yet, while a
release's source tarball holds every crate with its license texts. The AUR
packages' recipes and scripts, in `packaging/aur/`, are under the 0BSD
license (`packaging/aur/LICENSE`), as the AUR asks.
