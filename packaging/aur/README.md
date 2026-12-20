# Qrec on the AUR

`qrec` is Qrec's package in the Arch User Repository: makepkg builds the
release binary on the user's machine from the release's vendored source
tarball, against Arch's GTK, libadwaita, GStreamer and GES, and it runs
with Arch's ffmpeg, GStreamer plugins and `pactl`, which pacman installs
with it. With an AUR helper, or by hand:

```sh
paru -S qrec                     # or yay -S qrec
git clone https://aur.archlinux.org/qrec.git && cd qrec && makepkg -si
```

Building it takes about 7 minutes on 3 CPUs, 4 of them for the core's
tests (`makepkg --nocheck` skips them), and Arch's Rust (about 600 MiB),
which `makepkg -s` installs.

`qrec/PKGBUILD` is the package's recipe. The AUR's copy is this file with
the release tarball's sha256 in place of its one `'SKIP'` and the AUR's
pkgrel, with the `.SRCINFO` makepkg writes from it and `LICENSE`. Change
it here, never on the AUR. The release commit sets its `pkgver` with
Cargo.toml's version, and its `pkgrel` stays 1 here; the repository has
no `.SRCINFO`.

## How it builds

- **source**: the release's `qrec-<version>-vendored.tar.xz`
  (`packaging/source-tarball.sh`, `packaging/README.md`), saved under a
  local name that has the pkgrel, `qrec-<version>-<pkgrel>-vendored.tar.xz`.
  If a release's tarball is ever attached again under the same name (a
  moved tag), the AUR's next pkgrel makes makepkg download it, instead of
  checking the new sum against a cached file of the old one. It is the
  only source: the GUI's fonts are in the tarball's `data/fonts/`.
- **build()**: Arch's Rust template, `cargo build --frozen --release -p
  qrec` with `RUSTUP_TOOLCHAIN=stable` and `CARGO_TARGET_DIR=target`:
  offline, every crate from the tarball's `vendor/` (its
  `.cargo/config.toml`). It adds `--cap-lints=warn` to makepkg's
  `RUSTFLAGS`, so that the lints the workspace denies
  (`unsafe_op_in_unsafe_fn`, `unused_must_use`) only warn when Arch's
  rustc, newer than Qrec's CI's, finds new ones. Cargo passes the vendored
  crates `--cap-lints allow` before `RUSTFLAGS`, and rustc takes the first,
  so they stay silent.
- **check()**: `qrec-core`'s tests, `cargo test --frozen --release -p
  qrec-core`, as the Nix package and the .deb run them: the core is pure,
  and the other crates' tests need a session bus, devices and ffmpeg.
  makepkg keeps build()'s `RUSTFLAGS` for check(), so cargo compiles again
  only the crates whose features the tests change, and the tests' own.
- **package()**: the binary at `/usr/bin/qrec`, then `sh data/install.sh
  "$pkgdir/usr" "$pkgname"`: the desktop entry, the AppStream metainfo,
  the icons, the GUI's fonts in `/usr/share/qrec/fonts` (next to
  `/usr/bin`, where the window looks for them) and the license texts, all
  five in `/usr/share/licenses/qrec/` (below).
- **options=('!debug')**: Arch's makepkg.conf has `debug`, which would
  build every crate with `-C debuginfo=2` for a `qrec-debug` package that
  stays empty, as the release profile strips debug info (`strip =
  "debuginfo"`, Cargo.toml). Not `!lto`: makepkg's LTO flags are C's, and
  nothing here compiles C.

## What it depends on, and why

Together, `depends` and `optdepends` are the Arch run list of README's
source build (`packaging/distros/arch-run.txt`), the libraries Qrec links
that namcap finds and the list doesn't name, and the hicolor icon theme.
`package_data` (`crates/qrec-gui/tests/package_data.rs`) checks them
against the list, and `makedepends` against the build list
(`arch-build.txt`: base-devel, which makepkg assumes, and rust, which
provides cargo; the rest are depends).

| Field | Package | Why |
| --- | --- | --- |
| depends | cairo, glib2, glibc, graphene, gstreamer, gtk4, libgcc, pango | linked; namcap wants each, though the packages below bring them |
| depends | libadwaita | linked |
| depends | gst-editing-services | GES: linked, and its `nle` and `ges` plugins |
| depends | gst-plugins-base-libs | linked; compositor, videorate, videoconvertscale, app, audioconvert |
| depends | gst-plugins-good | v4l2src, pulsesrc, ximagesrc, matroska, flac, level |
| depends | gst-plugins-bad-libs | h264parse |
| depends | gst-plugins-ugly | x264enc: records on the CPU |
| depends | gst-libav | avdec_h264: the editor plays the takes |
| depends | gst-plugin-gtk4 | `gtk4paintablesink`, the window's canvas |
| depends | gst-plugin-pipewire | `pipewiresrc`: screens on Wayland |
| depends | gst-plugin-va | records with Intel and AMD GPUs (VA-API) |
| depends | ffmpeg | exports, and `ffprobe` reads the takes |
| depends | libpulse | `pactl` lists the mics and system audio; without it audio is off |
| depends | xdg-desktop-portal | screens on Wayland, with the desktop's backend |
| depends | hicolor-icon-theme | owns the app icon's folders |
| optdepends | xdg-desktop-portal-gnome, -kde, -wlr, -hyprland | the desktop's ScreenCast backend (README's table) |
| optdepends | pipewire-pulse | the sound server `pactl` talks to |
| optdepends | intel-media-driver, libva-intel-driver | Intel's VA drivers, Broadwell and newer, and older |
| optdepends | mesa | AMD's VA driver: the depends bring it already, and pacman shows it installed, so that AMD users see where it comes from |
| optdepends | wl-clipboard | `wl-copy` keeps a copied frame after Qrec quits |
| makedepends | cargo | Arch's rust or rustup provides it |

Left out: Arch's gst-plugins-bad (its one element Qrec could use is
`openh264enc`, which matters only without x264enc) and gst-plugins-base
(ALSA, Ogg, Opus, Theora, Vorbis: nothing Qrec uses), and v4l-utils
(nothing runs it). What pacman installs with it holds two GPU probers
that can stall GStreamer's plugin scan next to an NVIDIA GPU, `nvcodec`
and `vulkan`. The package filters nothing: Qrec's own runtime copy of the
plugin folder leaves them out of every scan (docs/ARCHITECTURE.md A§8.10).

## What it holds

- `/usr/bin/qrec`, stripped, with no wrapper;
- what `data/install.sh` installs: the desktop entry, the AppStream
  metainfo, the app icon (scalable, seven PNG sizes, symbolic), the GUI's
  three fonts in `/usr/share/qrec/fonts`, and the license texts.

The package is 8.1 MiB (zstd) and installs 19.5 MiB, nearly all of it the
binary.

## Licenses

`license=('GPL-3.0-or-later' 'OFL-1.1' 'ISC' 'MIT')`: Qrec's, the fonts',
and Lucide's for the GUI's icons, MIT for those derived from Feather, as
the metainfo and the Nix package name them (THIRD-PARTY.md). Their five
texts (`LICENSE`, `LICENSE-lucide.txt` and the fonts' `OFL-*.txt`) are in
`/usr/share/licenses/qrec/`: Arch keeps a package's licenses under its
name, and namcap wants a file there for each license Arch doesn't ship in
`/usr/share/licenses/spdx/` (OFL-1.1, ISC and MIT), so package() gives
install.sh the package's name as the license folder, instead of its
default `qrec/` and `qrec-fonts/`.

The files of this folder are 0BSD, as the AUR asks of what it hosts: the
PKGBUILD says so in its second line (`SPDX-License-Identifier`), and
`LICENSE` is the text the AUR's copy carries.

## Try it

```sh
packaging/aur/test.sh            # every package (qrec)
packaging/aur/test.sh qrec
```

The host needs docker and the dev shell's cargo, GNU tar and xz, which
make the tarball (`nix develop`). For each package, `test.sh` renders the
PKGBUILD as the AUR's copy is: `packaging/source-tarball.sh` makes the
vendored tarball of HEAD (or, when tracked files changed, of the files as
they are: `git stash create`), its sha256 takes the place of the
PKGBUILD's `'SKIP'`, and the tarball goes next to the PKGBUILD under the
name its source gives it. makepkg finds it there and downloads nothing, so
nothing comes from GitHub and a version that isn't released yet builds.
Then two containers of today's `archlinux:latest` run these steps, in
`summary.txt`:

1. `deps`, `builder`: `pacman -Syu` with base-devel and namcap, and an
   unprivileged user (makepkg refuses root) who may run pacman through
   sudo;
2. `srcinfo`: `makepkg --printsrcinfo`, the `.SRCINFO` the AUR shows;
   `namcap-pkgbuild`: namcap on the PKGBUILD, no error or warning;
3. `makepkg`: `makepkg --syncdeps`, the dependencies from Arch's
   repositories, then build(), check() and package(); no source may be
   downloaded;
4. `namcap-package`: namcap on the package, no error and no warning but
   those `test.sh` explains (below);
5. in a fresh container, `install`: `pacman -U`, as people install what
   they built; `version`: pacman has the package's version, and `qrec
   --version` the Cargo.toml's;
6. `files`: `/usr/bin/qrec` and every file `data/install.sh` installs are
   the package's, and this checkout's byte for byte, the fonts' sums
   `data/fonts/SHA256SUMS`'s, and the package has no other file; `ldd`:
   the binary's libraries are all there;
7. `doctor`: `packaging/distros/check.sh`'s doctor of the run list alone,
   here of what pacman installed, before the test installs anything of
   its own: `qrec doctor`, text and JSON (`run-list-doctor.json`), must
   exit 0 with screens and audio off (no display, no sound server), no
   required check failed and check.sh's `DOCTOR_OK` passed, pactl failing
   only to reach the sound server, and GStreamer scanning Arch's plugin
   folder through Qrec's copy without the GPU probers it holds; no
   registry may name one. The checks a container fails are info lines;
8. `tools`: the test's own, jq, Xvfb, D-Bus and procps;
9. `init`, `scene`, `take`, `export`, `window`, `fonts`:
   `packaging/deb/test.sh`'s steps, with the fake capture backend: a
   project, a scene of a screen, a camera and a mic, a 6 s take and its
   MP4 export, which `ffprobe` must read as H.264 and AAC; the window on a
   private Xvfb, still running after 30 s, with a screenshot, and its log
   saying the three bundled fonts resolve from `/usr/share/qrec/fonts`;
10. `registry`: after the take, the export and the window started
    GStreamer again, still no registry names a GPU prober.

Results go to `tmp/aur/<package>/out/` (`summary.txt` first, then a log
per step, the `.SRCINFO`, namcap's reports, the package and the
screenshot), the rendered PKGBUILD and the tarball to
`tmp/aur/<package>/in/`, the tarballs to `tmp/aur/source/`, and pacman's
downloads, which both containers use, to `tmp/aur/pacman-cache/`
(`QREC_AUR_DIR`, default `tmp/aur`). Containers run at `nice 19` on at
most `JOBS` CPUs (default 3; cargo's jobs too) and 12 GB, see this
checkout read-only, and get no device, display, session bus or sound
server. A failed step fails its package and prints the end of its log,
and the script exits 1 if a package failed. A run takes about 10 minutes,
most of it the build. The checks hold the package to this checkout
(`data/`, `DOCTOR_OK`, `DENIED`).

A container can't show a real session: the portal and PipeWire for
screens, the sound server, the global shortcuts, nor VA encoding, as a
container never gets a render node here. Those wait for a desktop or a
VM.

### What namcap and makepkg say

The warnings of namcap's that `test.sh` lets through (`NAMCAP_EXPECTED`
and `namcap_problems`):

- `dependency-not-needed` for the packages of the run list that no file
  links: the GStreamer plugins, ffmpeg, libpulse and xdg-desktop-portal,
  which Qrec loads or runs (ten on 2026-12-20);
- `unused-sodepend /usr/lib64/ld-linux-x86-64.so.2 usr/bin/qrec`: namcap's
  check, `ldd -r -u`, counts the dynamic loader as unused, though the
  binary takes `__tls_get_addr` from it.

Its info lines name the libraries' sonames (`libdepends-*`), which the
PKGBUILD doesn't use as dependencies, and `dependency-satisfied-optdepend
mesa` (above). makepkg warns `Package contains reference to $srcdir`: the
vendored crates' panic messages name their source files by the build
folder's path, as in most Rust packages. And Arch's cargo 1.100 warns that
no crate uses `[workspace.package]`'s `repository` and `authors`.

### Tried on (2026-12-20)

`test.sh qrec` with Qrec 0.2.1 as this folder was added, on the dev
machine at 3 CPUs, with that day's Arch: rustc 1.100.1, GTK 4.24.2,
libadwaita 1.10.0, GStreamer and GES 1.28.10, ffmpeg 9.1. Every step
passed, in 9m24s:

| Part | Took | What it did |
| --- | --- | --- |
| build | 7m30s | makepkg installed the depends (863 MiB in a bare container) and Rust (597 MiB); build() took 2m57s, check() 3m53s, with the core's 914 tests passing; namcap gave the warnings above and no error |
| package | | `qrec-0.2.1-1-x86_64.pkg.tar.zst`, 8.1 MiB, installs 19.5 MiB, nearly all of it the binary |
| try | 1m03s | `pacman -U` installed it with 243 packages in 14 s, then every step passed |

The doctor's failed checks were the ones a container can't pass (no
display, no sound server, no render node for VA: `gst.vah264enc`,
`vaapi`) and OpenH264, which neither Arch's ffmpeg nor what the package
installs has: recordings use x264enc and exports libx264. GStreamer scanned
Qrec's copy of `/usr/lib/gstreamer-1.0` without `nvcodec` and `vulkan`,
and no registry named either. The take and its export, 1920x1080 H.264
and AAC, worked, and the window drew with GL on Mesa's llvmpipe
(`GskGLRenderer`), with the bundled fonts. Its D-Bus session started
xdg-desktop-portal, whose 15 warnings were about what a container lacks
(PipeWire, a display for the GTK backend it fell back to).

## In CI

`.github/workflows/aur.yml` runs `test.sh` for each package (a matrix of
one, `qrec`) on 4 CPUs, with the tarball made from the flake's cargo, GNU
tar and xz, as the release's is (`nix shell --inputs-from .`). The
summary is the job's, and `tmp/aur/<package>/out/` its
`qrec-aur-<package>` artifact. It runs on pushes to main and
distribution-work and pull requests that change what it builds or checks
(this folder, the tarball's script, `data/`, `crates/`, the Cargo
manifest and lock, `LICENSE`, which package() installs, `flake.lock`,
whose nixpkgs has the tools that make the tarball, the Arch lists,
`packaging/distros/check.sh` and `packaging/deb/test.sh`, whose steps it
runs, and the workflow), every Monday, as Arch changes every day, and by
hand. It only tests: it has no secret and no environment, and no release
waits for it. The maintainer publishes to the AUR by hand.

## Maintainer

Luiz de Oliveira, in the PKGBUILD's first line in the AUR's usual form,
`<luizcarlos1405 at gmail dot com>`: the .deb's maintainer
(`package_data` checks that they agree).

## Known limits

- x86_64 only, as the AppImage and the .deb are.
- The first release with a vendored tarball is 0.3.0: until it is out,
  only `test.sh` builds the PKGBUILD.
- Arch moves: a package rename or split (as gst-plugin-va's was) makes
  the package uninstallable until a pkgrel fixes its depends. The weekly
  CI run finds it.
- The notices of the Rust crates compiled into the binary aren't
  installed, as in every package so far: THIRD-PARTY.md names their
  licenses, and the tarball holds their texts.
