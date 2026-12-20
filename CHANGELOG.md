# Changelog

## Unreleased

### New

- After its first frame, the window's log says how it draws: with GL
  through EGL or GLX, OpenGL or OpenGL ES, naming the GPU and the driver,
  or with Cairo and why. Copy report on the missing-dependencies page
  includes it. When the window draws in software on the Mesa EGL Qrec
  chose next to an NVIDIA GPU (NVIDIA renders the desktop, as with X11's
  PRIME output), both say so, and how to give EGL to NVIDIA's driver:
  `__EGL_VENDOR_LIBRARY_FILENAMES`, which Qrec leaves alone when you set
  it.
- README explains how to build Qrec from source on Arch, Debian testing
  and Ubuntu 26.04 and install it under `/usr/local` or `~/.local`: the
  packages that build it and those it runs with (kept as lists in
  `packaging/distros/`), then `cargo build` and `data/install.sh`. CI
  builds Qrec this way on all three every week and runs its tests and
  `qrec doctor` there, the doctor also with only the packages Qrec runs
  with installed.
- Each release now has its source with every Rust crate Qrec builds with,
  `qrec-<version>-vendored.tar.xz`, so that it builds with no network:
  `cargo build --frozen --release` in its folder, with the packages README
  lists for a source build. The `.sha256` file is its checksum, and
  `packaging/source-tarball.sh` makes the same bytes again from the
  release's tag in the dev shell (`packaging/README.md`).
- A .deb for Ubuntu 26.04 and newer and Debian testing,
  `qrec_<version>-1_amd64.deb`, next to the AppImage:
  `sudo apt install ./qrec_<version>-1_amd64.deb` installs Qrec with the
  distribution's GTK, GStreamer and ffmpeg, and the Intel VA drivers,
  `wl-clipboard` and `xdg-desktop-portal` it recommends.
  `packaging/deb/build.sh` builds it from the release's source tarball in
  an Ubuntu 26.04 container, with no network (`packaging/deb/README.md`).
  CI installs each one with apt and tries it on Ubuntu 26.04, with and
  without what it recommends, and on Debian testing and Ubuntu's newest
  release (`packaging/deb/test.sh`).

### Changed

- On Debian and Ubuntu, `qrec doctor` now gives the `sudo apt install`
  line for more of what it finds missing: GES (libges-1.0-0), GStreamer's
  base, good and bad plugins, x264enc (gstreamer1.0-plugins-ugly),
  openh264enc and the VA plugin (gstreamer1.0-plugins-bad), the H.264
  decoder (gstreamer1.0-libav) and pactl (pulseaudio-utils). On Arch it
  names libpulse for pactl, and gst-plugins-base-libs and
  gst-plugins-bad-libs, which hold the plugins Qrec uses, in place of
  gst-plugins-base and gst-plugins-bad. CI checks every week that these
  packages exist on Arch, Debian testing and Ubuntu 26.04.
- Qrec is now under the GNU General Public License, version 3 or later
  (GPL-3.0-or-later), instead of the MIT license. Releases up to 0.2.1
  stay under the MIT license.
- The AppImage no longer bundles GStreamer's Vulkan plugin, which Qrec
  doesn't use. While GStreamer listed its plugins, that plugin started
  Vulkan, and on a computer with an NVIDIA GPU Vulkan could load NVIDIA's
  driver.
- The Nix package now also ignores a session's `GST_PLUGIN_PATH`, as it
  did `GST_PLUGIN_PATH_1_0` and as the AppImage does: GStreamer scans the
  package's own plugins only.
- On a computer with an NVIDIA GPU next to an Intel or AMD one, Qrec keeps
  EGL and Vulkan off NVIDIA's drivers only while the NVIDIA GPU drives no
  screen, as a laptop's offload GPU, which may sleep. When a screen is
  plugged into the NVIDIA GPU, or it is the GPU the computer boots on,
  Qrec now leaves both to the system, NVIDIA's drivers included. Until
  now the window's EGL stayed on Mesa there, which can't draw for a
  desktop that NVIDIA renders, so the window could draw in software or
  fail to use GL, on X11 especially. In the AppImage, the host's NVIDIA EGL
  is then tried first. Recording still uses the Intel or AMD GPU's VA-API.
  Qrec reads the screens from sysfs, without opening the GPU, and the log
  and `qrec doctor` say when NVIDIA drives one.
- The Nix package's JetBrains Mono is now upstream's release build, the
  file the AppImage has always had, instead of nixpkgs' build of the same
  version. Every package installs the GUI's fonts and their licenses from
  the source's `data/fonts/` with `data/install.sh`. The AppStream metadata
  names the licenses of the fonts and icons Qrec ships next to its own:
  `GPL-3.0-or-later AND OFL-1.1 AND ISC AND MIT`.

### Fixed

- On a computer with an NVIDIA GPU next to an Intel or AMD one, and
  32-bit Mesa installed beside the 64-bit one (Fedora with Steam, for
  example), the window pointed Vulkan at the 32-bit Intel or AMD driver,
  which a 64-bit program can't load. It now takes the driver for its own
  architecture.
- Inside the AppImage, on a computer with an NVIDIA GPU next to the Intel
  or AMD one Qrec records with, a `VK_ICD_FILENAMES` you set had no
  effect: the AppImage sets `VK_DRIVER_FILES`, which Vulkan reads instead
  of it, and Qrec's report called that list yours. Qrec now puts your
  value in `VK_DRIVER_FILES` too.
- On a computer with an NVIDIA GPU next to the Intel or AMD one Qrec
  records with, only the window kept Vulkan on the Intel or AMD GPU's
  driver. Every Qrec process does now, while the NVIDIA GPU drives no
  screen (above), so the command line, `qrec doctor` and the headless
  recording host don't let Vulkan load NVIDIA's driver either.
- Where GStreamer comes from the distribution's packages (Qrec built from
  source on Arch, Debian or Ubuntu, for example), GStreamer loaded its
  GPU-probing plugins (nvcodec, qsv, msdk, hip, vaapi and vulkan) while it
  listed its plugins, which could hang Qrec's start on a computer with an
  NVIDIA GPU. Qrec uses none of them, and now points GStreamer at a copy of
  each plugin folder without them: a folder of links in `~/.cache/qrec`.
  `qrec doctor` and the logs say which folders it replaced.
- `qrec doctor` didn't list what Qrec changed in the GPU environment when
  it started (the VA-API driver, Vulkan's driver list, a plugin folder's
  copy) or what it left alone because you had set it; only
  `qrec --json doctor` did. It lists them now, under the VA-API device
  line, as the window's Copy report does.
- On a desktop where no portal opens files (no xdg-desktop-portal, or one
  without its OpenURI part), the app Qrec opened a file in (Open file,
  Open log, `keys.toml`) inherited the GPU and GStreamer settings Qrec
  makes for itself: its VA-API, EGL and Vulkan drivers, its GStreamer
  registry, and empty LV2, LADSPA and frei0r paths. The app now gets the
  environment Qrec started with. So do a project opened from the project
  picker and a picker opened from a window, which then make their own
  settings from yours. Where a portal opens files, it starts the app in
  your session's environment, as before.
- The AppImage carried no license texts as files: neither Qrec's own
  license nor Lucide's, and the fonts' OFL texts only inside the program.
  It now has them where the other packages do, in `share/licenses/qrec`
  and `share/licenses/qrec-fonts`.

## 0.2.1 (2026-11-17)

A fix for the saved scenes' menu.

### Get it

- **The AppImage**, `Qrec-0.2.1-x86_64.AppImage`: `chmod +x` it and run
  it, as before. The `.sha256` file is its checksum, and `.build.txt`
  lists what it was built from.
- **Nix**: `nix run github:luizcarlos1405/qrec/v0.2.1`, or
  `nix profile install github:luizcarlos1405/qrec/v0.2.1`. In a NixOS
  flake, the input is `qrec.url = "github:luizcarlos1405/qrec/v0.2.1";`.

### Fixed

- A saved scene's ⋮ in the scene menu opened empty. It lists Rename…,
  Replace with current scene, Duplicate and Delete… again. Delete… and
  Replace close the menu and ask first; Duplicate keeps the menu open, the
  copy under the original.
- The Add layer and Add audio track menus say "No sources found" when
  nothing was found, instead of opening empty.

## 0.2.0 (2026-11-16)

Three new autocut options (issue #15), and the autocut page shows its
analysis as it runs.

### Get it

- **The AppImage**, `Qrec-0.2.0-x86_64.AppImage`: `chmod +x` it and run
  it, as with 0.1.0. The `.sha256` file is its checksum, and `.build.txt`
  lists what it was built from.
- **Nix**: `nix run github:luizcarlos1405/qrec/v0.2.0`, or
  `nix profile install github:luizcarlos1405/qrec/v0.2.0`. In a NixOS
  flake, the input is `qrec.url = "github:luizcarlos1405/qrec/v0.2.0";`.

### Before you update

- **Projects move to a new file version.** 0.2.0 opens a 0.1.0 project as
  it is. The first change to it saves the old file as
  `.qrec/qrec.v1.json.bak` and rewrites `qrec.json` as version 2; undo and
  redo keep working across it. From then on Qrec 0.1.0 refuses the project
  ("the project was saved by a newer Qrec"), so update every Qrec you open
  it with.

### New

- **Trim edges only.** Autocut removes only the silence before the first
  sound and after the last, and leaves the pauses in between. It's a
  switch on the autocut page and in Settings › Autocut, and
  `qrec autocut --edges-only`.
- **Keep a previewed cut.** On the autocut page, click a hatched silence on
  the timeline, or uncheck its row, to keep it; Apply cuts the rest. Kept
  cuts belong to that one cut: they aren't saved, and the run after every
  take doesn't use them. `qrec autocut --keep <clip>:<in>-<out>` does the
  same, with the ranges the dry run lists.
- **Silence on several tracks.** The autocut page's "Detect silence on"
  can check several tracks, and autocut cuts only where all of them are
  silent, so a sound on any of them stays. They share one threshold.
  `qrec autocut --track` can be repeated.
- **The autocut page shows its analysis.** When a change has to analyze
  the takes again, the page says how far it got ("Analyzing take 8 ·
  40%"), dims the old plan and takes its hatches off the timeline until
  the new plan is ready.
- The autocut page opens on an empty timeline, so autocut can be set up,
  or set to run after every take, before the first recording.
- Threshold, Min silence, Padding and Min keep explain themselves on
  hover, on the autocut page and in Settings › Autocut.

### Changed

- The timeline hatches what autocut would cut at the project's settings,
  with the padding it keeps beside each cut in blue. After a cut, the lane
  is clean.
- Min keep counts a fragment's sound, not its padding, and its default is
  now 50 ms. A click that split a silence in two no longer stays behind as
  a short clip.
- The picker's New project starts with what the search has, so a project
  the search didn't find can be made without typing its name again.

## 0.1.0 (2026-11-13)

The first release: a screen and camera recorder for Linux with a built-in
editor, made for one loop: press R, talk, press R, repeat.

### Get it

- **The AppImage**, `Qrec-0.1.0-x86_64.AppImage`: one file for x86_64
  Linux. It brings its own GTK, GStreamer, ffmpeg and Mesa, so it runs
  where the system's GTK is older (Ubuntu 24.04, Debian 13, Fedora and Arch
  were tried). `chmod +x` it and run it: it needs neither FUSE nor root.
  The `.sha256` file is its checksum, and `.build.txt` lists what it was
  built from.
- **Nix**, with flakes: `nix run github:luizcarlos1405/qrec/v0.1.0`, or
  `nix profile install github:luizcarlos1405/qrec/v0.1.0`. On NixOS the
  AppImage runs too, through `appimage-run`, but the flake is native there.

### What it does

- Records screens (through the desktop portal on Wayland, `ximagesrc` on
  X11), cameras, microphones and system audio, each layer and track to its
  own file. `R` starts and stops a take and `D` discards the last one;
  `qrec record toggle` does the same from a global shortcut, and
  `qrec doctor` prints the shortcut setup for your desktop.
- Every take lands on a magnetic timeline: trim, split and reorder clips,
  autocut the silences, and undo anything, even after a restart.
- Exports MP4 or WebM (H.264, VP9 or AV1) while you keep editing, saves
  frames as PNG and copies them to the clipboard.
- Saved scenes, a project picker and named project folders.
- The `qrec` command line drives the same project as the window, with
  `--json` for scripts and LLM agents (`qrec agent-guide`).
- `qrec doctor` checks the machine and says what to install.
- Keyboard first, with four themes.

### Known limits

- Only niri has been tested on a real session. GNOME, KDE Plasma, the
  wlroots compositors, Hyprland and X11 desktops should work, but nobody
  has tried them yet: please report what you find.
- Recordings use VA-API on Intel and AMD GPUs, and x264 or OpenH264
  elsewhere. NVIDIA's encoder isn't used, and from the AppImage, a machine
  with only an NVIDIA GPU draws the window in software.
- x86_64 only. There are no distribution packages or Flatpak yet; an AUR
  package and a .deb are next (issue #9).
