# The Qrec AppImage

One file that runs Qrec on x86_64 Linux distributions whatever their GTK:
Ubuntu 24.04, Debian 13, Fedora 45 and Arch were tried (below). It is made the
way pkgforge-dev's [Anylinux AppImages] are: Qrec is built in an Arch Linux
container against Arch's packages, then [quick-sharun] bundles it with every
library it loads, dlopened ones included, glibc and Mesa among them. From the
host it takes only the kernel, the session (display, portals, PipeWire or
PulseAudio, D-Bus) and the NVIDIA driver, if there is one. It needs neither
FUSE nor user namespaces: without FUSE it extracts itself and runs.

[Anylinux AppImages]: https://pkgforge-dev.github.io/Anylinux-AppImages/HOW-TO-MAKE-THESE.html
[quick-sharun]: https://github.com/pkgforge-dev/Anylinux-AppImages/blob/main/useful-tools/quick-sharun.sh

## Build it

```sh
packaging/appimage/build.sh              # tmp/appimage/out/Qrec-<version>-x86_64.AppImage
packaging/appimage/build.sh --builder    # only (re)make the builder image
```

The host needs `docker`, nothing else (no Nix shell). The first run makes the
builder image, `qrec-appimage-builder:2026-12-16-r2` (about 3.2 GB): Arch
Linux with the packages of one day of the Arch Linux Archive and pkgforge-dev's
debloated Mesa and glycin-ng. Then each build:

1. compiles `qrec` (`cargo build --release --locked`) from this checkout,
   mounted read-only, and installs it to the container's `/usr` with what
   `data/install.sh` installs for every package: its desktop entry, icons
   and metainfo, the GUI's fonts (`data/fonts/`, in `/usr/share/qrec/fonts`)
   and the license texts;
2. deletes the GStreamer plugins Qrec must not load (`DROP_GST_PLUGINS`; after
   step 3, `tune_appdir` stops the build if one was bundled): the six GPU
   probers Qrec keeps out of every plugin scan (`gst_plugins::DENIED`, A§8.10;
   a test keeps the list holding them), of which Arch installs `nvcodec` and
   `vulkan` with gst-plugins-bad-libs (`qsv`, `msdk` and `hip` are packages of
   their own, and Arch has no gstreamer-vaapi: those four are listed for
   safety), and `python` (Arch's GES pulls in gst-python, which would start a
   Python without its standard library in every registry scan);
3. runs quick-sharun on `qrec`, `ffmpeg`, `ffprobe`, `pactl` and `wl-copy`,
   whose dlopen survey runs the window on a test-pattern project under Xvfb for
   25 s;
4. puts the unpatched `qrec` back, adds the Adwaita icon theme, the license
   texts and Qrec's environment (below), makes the AppImage and lets its
   runtime extract images of any size when FUSE is missing
   (`URUNTIME_EXTRACT=2`). The image is
   squashfs (zstd, 1 MiB blocks) behind uruntime's squashfs runtime, made by
   `build.sh` in place of quick-sharun's appimagetool, which makes DwarFS
   images only: `appimage-run` (NixOS), AppImageLauncher and appimaged read
   squashfs AppImages only.

Containers run at `nice 19` on at most `JOBS` CPUs (default 3). Everything goes
under `tmp/appimage/` (`QREC_APPIMAGE_DIR`), owned by you: `out/` (the
AppImage, `Qrec-<version>-<commit>-x86_64.AppImage`, or
`Qrec-<version>-x86_64.AppImage` when built at the tag `v<version>`; its
`.sha256`; and `.build.txt` with every package version), `build/AppDir`, the
Cargo cache (`cargo-home/`, `target/`) and `cache/` (quick-sharun,
uruntime). With the builder image and the Cargo cache in place, a build takes
about 3 minutes; making the builder image downloads about 460 MB from the
archive (2 GB installed), and a cold `cargo build` adds about 4 minutes.
`ARCH_SNAPSHOT=YYYY/MM/DD` picks another archive day (and makes a new builder
image). pkgforge-dev rebuilds its debloated Mesa when Arch's moves on, so a
new builder image stops with "the debloated Mesa is …, the snapshot's is …"
once theirs is newer than the archive day's: then the archive day moves to
one whose Mesa is theirs, and the base image to a `latest` from before it
(0.3.0's build moved them from 2026-11-09 to 2026-12-16). A change to the
builder itself (`PACKAGES`, `DEBLOATED`, `prepare_builder`) bumps
`BUILDER_REVISION`, the tag's `r2`. CI
(`.github/workflows/packages.yml`) keys its cached builder image on those
definitions in `build.sh`, so editing the rest of the script reuses it.

## Try it

```sh
packaging/appimage/test.sh                    # the newest AppImage, the four images
packaging/appimage/test.sh tmp/appimage/out/Qrec-….AppImage fedora:latest
QREC_TEST_VA=1 packaging/appimage/test.sh     # also VA-API on this machine's Intel or AMD GPU
```

Each container (`ubuntu:24.04`, `debian:13`, `fedora:latest`,
`archlinux:latest` by default) gets the AppImage read-only and no `/dev/fuse`,
installs only Xvfb and D-Bus, and runs `--version` and `doctor` (with the
real backend: without a display, screens are off and everything else must
come from the bundle; the report must name the AppImage and no package
manager), then with the fake capture backend: `sources list`; `init`, a
scene, a take and an MP4 export checked with the bundled `ffprobe`; a take
started by one AppImage run and stopped by another; the window on a private
Xvfb, with a screenshot, the renderer GTK picked (Cairo without a render
node, GL with one) and the GL context it made; `--appimage-extract-and-run`;
and the GUI's fonts and the license texts in the AppImage (`share/qrec/fonts`
and `share/licenses`, which `--appimage-extract` takes out): 20 checks.
Results go to
`tmp/appimage/test/<image>/summary.txt` (with Qrec's `gpu:` log lines),
screenshots to `tmp/appimage/shots/<image>.png`. Nothing uses the host's
display, session bus or FUSE. With `QREC_TEST_VA=1` each container also gets
the host's first Intel or AMD render node, never an NVIDIA one, and no other
device.

On a kernel that hands AppImages to an interpreter of the host's through
binfmt_misc (NixOS's `programs.appimage.binfmt`, which runs `appimage-run`), a
container can't start one: that interpreter isn't in it. `test.sh` then tests a
copy whose AppImage magic (ELF ident bytes 8–10, `AI\2`) is zeroed, which the
kernel runs itself. uruntime doesn't read those bytes, so the copy behaves as
the AppImage does on a host without that handler.

### Tried on (2026-11-10)

| Image | glibc | Result |
| --- | --- | --- |
| `ubuntu:24.04` (24.04.5) | 2.39 | all 19 checks pass |
| `debian:13` | 2.41 | all 19 checks pass |
| `fedora:latest` (45) | 2.44 | all 19 checks pass |
| `archlinux:latest` | 2.44 | all 19 checks pass |

(The fonts and license texts check, the 20th, came after these runs.)

None of them had GTK, GStreamer, libadwaita or ffmpeg installed. The window's
log has one warning on each, that there is no accessibility bus (the containers
run no AT-SPI). A container sees the host's render nodes in sysfs (here an
Intel Arrow Lake iGPU and an NVIDIA GPU, NVIDIA's kernel module loaded) but
gets no device node, so the window drew with Cairo (`GskCairoRenderer`, no GL
context), Qrec's log saying why, and EGL went to the bundled Mesa, Vulkan to
its `anv` (sharun's `VK_DRIVER_FILES`, the bundle's, replaced). The doctor
named the AppImage (`AppImage: /opt/qrec.AppImage
(APPDIR=/tmp/appimage_extracted_…)`), said `/dev/dri/renderD128 can't be
opened: No such file or directory` in its VA-API rows, with how to give a
container the node, and named no package manager. With `QREC_TEST_VA=1` on that
iGPU (`8086:7d51`, i915), the doctor bound GStreamer's `vah264enc` to the node
and ffmpeg's `h264_vaapi` check passed, both on the bundled `iHD`, and an
earlier run had the bundled ffmpeg encode 1080p with `h264_vaapi`; the window
kept GL then, though on softpipe: Xvfb has no DRI3, so Mesa can't draw on the
GPU there. The fake backend records with x264 and exports with libx264
everywhere (Qrec skips VA-API under it), so the takes themselves don't show
the GPU.

A take started by one AppImage run and stopped by another worked on all four,
and in two more cases tried by hand: FUSE mounts, as root and as a user with
the setuid `fusermount3`. The headless host runs from the mount or the
extracted folder and outlives the CLI that started it: uruntime keeps a mount
while a process runs from it, and an extracted folder while its subreaper still
has descendants.

## Pins

| What | Version | From |
| --- | --- | --- |
| Base image | `archlinux:latest` of 2026-12-14, `sha256:41533ff3…c08c` | Docker Hub |
| Arch packages | the Arch Linux Archive of 2026-12-16 | `https://archive.archlinux.org/repos/2026/12/16/` |
| quick-sharun | `pkgforge-dev/Anylinux-AppImages` at `3bc6529` (2026-11-09), sha256 checked | `https://raw.githubusercontent.com/pkgforge-dev/Anylinux-AppImages/3bc6529073bf952de8db7b62c86380dbcdb38b64/useful-tools/quick-sharun.sh` |
| sharun, `anylinux.so` | Anylinux-sharun 3.8.3, sha256 pinned by quick-sharun | `https://github.com/pkgforge-dev/Anylinux-sharun/releases/download/3.8.3/sharun+helper-libs-x86_64.tar` |
| uruntime | 0.8.1, the squashfs runtimes, sha256 checked: the lite one starts the AppImage, the full one's `mksquashfs` makes its image | `https://github.com/VHSgunzo/uruntime/releases/download/v0.8.1/uruntime-appimage-squashfs{,-lite}-x86_64` |
| cross-libc-dlopen | 0.2.10, sha256 pinned by quick-sharun | `https://github.com/pkgforge-dev/cross-libc-dlopen/releases/download/v0.2.10/cross-libc-dlopen-x86_64.tar` |
| Mesa, its Vulkan drivers, glycin-ng | pkgforge-dev's debloated builds (below): Mesa 26.3.2-1 built 2026-12-16 (`mesa-mini` sha256 `95b4f764…`), glycin-ng 0.6.0-1 built 2026-12-03 (`cc5c0e67…`) | `https://github.com/pkgforge-dev/archlinux-pkgs-debloated/releases/download/continuous/{mesa,vulkan-intel,vulkan-radeon,vulkan-virtio,glycin}-mini-x86_64.pkg.tar.zst` |
| The GUI's fonts | Fraunces 1.000, Atkinson Hyperlegible Next 2.001, JetBrains Mono 2.304 | `data/fonts/` in the checkout, with their sha256s (`SHA256SUMS`); `THIRD-PARTY.md` gives each upstream archive |
| Rust | Arch's 1.100.1, with `Cargo.lock` (`--locked`) | the archive day |

The one input that can't be pinned is pkgforge-dev's debloated packages:
they are published only as a rolling `continuous` release whose files get
replaced. The builder fetches them itself, refuses a Mesa whose version isn't
the snapshot's, and keeps their sha256s and build dates in the image
(`/opt/qrec-appimage/debloated.txt`) and in each AppImage's `.build.txt`.
The fonts are the files every package installs (`data/install.sh`), the bytes
the AppImage has shipped since 0.1.0, when the build still downloaded them.

## What it holds

From the archive day unless said otherwise:

| Part | Version | Notes |
| --- | --- | --- |
| Qrec | the checkout's `qrec`, release profile | `shared/bin/qrec` |
| glibc, its loader | 2.44 | `ld-linux-x86-64.so.2` loads every bundled binary |
| GTK 4, libadwaita | 4.24.2, 1.10.0 | with the GSettings schemas (and dconf's GIO module), the Adwaita 51 icon theme and cursors, hicolor, XKB data (xkeyboard-config 2.49), X11 locale and compose data, MIME data |
| Image loading | gdk-pixbuf 2.44.8 with glycin-ng 0.6.0 (debloated), librsvg 2.63.5 | gdk-pixbuf 2.44 has no loader modules: glycin-ng decodes the formats, SVG through resvg, in-process, sandboxed with Landlock instead of GNOME glycin's bwrap (no user namespaces) |
| GStreamer | 1.28.10 | core, `gst-plugin-scanner`, base, good, bad (without nvcodec, qsv, msdk, hip, vulkan), ugly, libav, VA (`gst-plugin-va`), `pipewiresrc` (PipeWire 1.6.12), GES, gst-plugins-rs' `gtk4paintablesink` (0.15.4) |
| ffmpeg, ffprobe | 9.1 | Arch's build: libx264, libvpx, libopus, libsvtav1 (4.3.0), the native AAC encoder, VA-API; no libopenh264 (below) |
| pactl | PulseAudio 17.0 | talks to the host's PulseAudio or pipewire-pulse |
| wl-copy | wl-clipboard 2.3.0 | serves a copied image after Qrec quits |
| Mesa | 26.3.2, debloated: no LLVM | EGL/GL (iris, crocus, radeonsi, r600, nouveau, virgl, zink, softpipe), GBM, Vulkan (anv, hasvk, radv, venus), VA-API (`radeonsi`, `r600`, `nouveau`, `virtio_gpu`) |
| VA-API | libva 2.24.1, intel-media-driver 26.3.5 (`iHD`, with its non-free kernels, which encode), libva-intel-driver 2.4.5 (`i965`) | in `lib/dri` |
| libglvnd | 1.7.1 | EGL/GL dispatch |
| Fonts | Fraunces, Atkinson Hyperlegible Next, JetBrains Mono (`data/fonts/`) | `share/qrec/fonts`, where the GUI looks (`<exe>/../share/qrec/fonts`), with their OFL texts in `share/licenses/qrec-fonts` |
| Licenses | Qrec's (`LICENSE`, GPL-3.0-or-later) and Lucide's (`LICENSE-lucide.txt`, ISC and MIT), as `data/install.sh` installs them | `share/licenses/qrec`; the fonts' OFL texts are in `share/licenses/qrec-fonts` (THIRD-PARTY.md) |
| Desktop entry, icon | `com.rsensato.qrec.desktop`, its 256 px icon and `.DirIcon` at the root | the hicolor icons in `share/icons` |
| AppStream metadata | `com.rsensato.qrec.metainfo.xml` (`data/`) | `share/metainfo`, linked from `usr/share/metainfo` |

Qrec runs nothing from v4l-utils (cameras come from GStreamer, PipeWire and
sysfs), so it isn't bundled; only the Nix wrapper's `PATH` has it.

## How it starts

The AppImage is uruntime with a squashfs image. uruntime mounts it with FUSE
when it can (a stable mount point, dropped 5 s after the last process running
from it is gone), else extracts it to `/tmp/appimage_extracted_<hash>`, runs
it from there as a child subreaper that waits for every process started from
it, and deletes it after. In the containers here (3 CPUs), `qrec --version`
took 0.4 s on a fresh mount (as a user with the setuid `fusermount3`), 0.06 s
on one still mounted, and 0.8 s when it extracts; the first run on a machine
scans GStreamer's plugins into the AppImage's registry (about 1 s more).
Then:

1. `AppRun` (sharun) sets `APPDIR` and runs `AppRun.sh`, which sources
   `AppRun.lib` and `bin/*.hook`. `AppRun.lib` points `XDG_CACHE_HOME` at
   `~/.cache/AppImage-Cache`: Qrec's capabilities cache and GStreamer registry
   there are the AppImage's own, apart from an installed Qrec's.
2. `bin/qrec` is sharun again: it reads `.env`, sets the bundle's variables
   (`GST_PLUGIN_*`, `GST_PLUGIN_SCANNER`, `LIBVA_DRIVERS_PATH`,
   `__EGL_VENDOR_LIBRARY_DIRS`, `VK_DRIVER_FILES`, `GIO_MODULE_DIR`,
   `GSETTINGS_SCHEMA_DIR`, `XDG_DATA_DIRS` with `$APPDIR/share` first,
   `PIPEWIRE_MODULE_DIR`, `SPA_PLUGIN_DIR`, `PATH` with `$APPDIR/bin` first, …)
   and starts `shared/bin/qrec` with the bundled loader and `--library-path`,
   in the same process: `/proc/self/exe` stays `$APPDIR/bin/qrec`, so Qrec
   finds its fonts and starts its probe children and headless host from there,
   and finds the bundled `ffmpeg` and `pactl` on `PATH`.
3. `anylinux.so`, preloaded, cleans the environment of the programs outside
   the AppImage that Qrec starts (the app Open file starts where no portal
   does, say), and keeps glibc's NSS to the bundled modules. It drops the
   variables on its own list (GStreamer's plugin paths and scanner, the EGL,
   Vulkan and VA-API driver lists, `GIO_MODULE_DIR`, `GSETTINGS_SCHEMA_DIR`,
   PipeWire's and SPA's modules, the LADSPA and frei0r paths, …), and only
   where the value names `$APPDIR`. `PATH` and `XDG_DATA_DIRS` aren't on that
   list: such a program keeps sharun's `$APPDIR/bin` and `$APPDIR/share`
   first. Qrec first gives it back the variables its own startup changed,
   and only those, as they were before (A§8.10): sharun's, which
   `anylinux.so` then drops, or the user's.

What `build.sh` adds (`tune_appdir`):

- `.env`: GStreamer scans the bundled plugins only (`GST_PLUGIN_SYSTEM_PATH_1_0`
  and `GST_PLUGIN_SYSTEM_PATH` set, `GST_PLUGIN_PATH`, `GST_PLUGIN_PATH_1_0` and
  `GST_PLUGIN_SCANNER_1_0` unset), as the flake's wrapper does.
- No startup hook of Qrec's: the prototype's `bin/50-qrec-egl.hook` is gone,
  since Qrec applies its GPU rules from inside the AppImage (A§8.10). It
  knows the AppImage by `$APPDIR` holding its executable, takes the bundle's
  EGL and Vulkan manifests first, and replaces the
  `__EGL_VENDOR_LIBRARY_FILENAMES` and `VK_DRIVER_FILES` that sharun points
  into `$APPDIR`: with an Intel or AMD render node, EGL loads the bundled Mesa
  only, never NVIDIA's driver or the host's Mesa (NixOS's
  `/run/opengl-driver`), unless an NVIDIA card drives a screen (one of its
  connectors is connected, or it is the boot VGA device): then Qrec replaces
  neither, as natively, and sharun's lists stay, the host's NVIDIA EGL first,
  then the bundled Mesa, and the bundled Vulkan drivers with the host's
  NVIDIA one; with NVIDIA alone, sharun's default puts the host's NVIDIA
  driver first; without a render node it may open, the window draws with
  Cairo (`GDK_DISABLE=gl,vulkan`). Values pointing elsewhere are the user's
  and stay. The window's log says what it set and why ("gpu: …").
- The AppStream metadata, `share/metainfo/com.rsensato.qrec.metainfo.xml`,
  and the desktop entry it launches, a link to the root's in
  `share/applications`, with `usr/share/metainfo` and `usr/share/applications`
  linking to them: an extracted AppImage then has them where AppImage tools,
  catalogs and `appstreamcli validate-tree` look (it passes). quick-sharun
  copies neither, and pkgforge's appimagetool reads neither (it checks
  `AppRun`, `.DirIcon` and the root's desktop entry), so it says nothing about
  them.
- `qrec` isn't patched. quick-sharun rewrites `/usr/share` and `/usr/lib` in
  every binary that names them, to `/tmp` links into the AppImage; in Qrec
  those are lookups of the host's (`/usr/share/zoneinfo`, the VA driver
  directories, `os-release`).
- The Adwaita icon theme: quick-sharun bundles only hicolor.
- The license texts `data/install.sh` installed: `share/licenses/qrec`
  (Qrec's and Lucide's) and `share/licenses/qrec-fonts` (the fonts' OFL
  texts, which the OFL asks to go with the fonts). quick-sharun copies
  `/usr/share/qrec`, the folder named after the binary, and the share
  folders whose names the binary holds, so neither of these. The build
  stops if one of the five texts is missing, as it does for a font, and
  `test.sh` looks for the fonts and the texts in the AppImage itself.

## Known limits

- **NVIDIA's driver can't be bundled.** With NVIDIA alone, the window draws
  with the host's NVIDIA EGL (sharun loads it next to the bundled glibc;
  untested here); recordings use x264 on the CPU, since NVIDIA has no VA-API
  encoder and Qrec never probes an NVIDIA node. With an Intel or AMD GPU next
  to it, Qrec records with that one, as natively; the window draws on it too
  while NVIDIA drives no screen, and while NVIDIA does, glvnd tries the
  host's NVIDIA EGL first (untested here).
- **No llvmpipe.** The debloated Mesa has no LLVM. Without a render node Qrec
  may open (a VM without 3D, a container), the window draws with GTK's Cairo
  renderer instead, as Qrec's pixman GUI suites do. Where Mesa has a node but
  can't draw on it, GL runs on softpipe, much slower than with a
  distribution's Mesa: an X server that renders on NVIDIA through the iGPU's
  outputs (PRIME output, which sysfs doesn't show), or an X server without
  DRI3 (Xvfb, a VNC server).
- **AMD** gets radeonsi built without LLVM (ACO compiles its shaders) and
  without Mesa's check for newer amdgpu kernels; not tried on AMD hardware.
- **ffmpeg has no libopenh264**: Arch builds it without. MP4 exports use
  h264_vaapi or libx264, which is always there, so Qrec's libopenh264 fallback
  never runs (`qrec doctor` lists it as optional). GStreamer's `openh264enc` is
  bundled.
- **NixOS with `programs.appimage.binfmt`** hands every AppImage to
  `appimage-run`, which unpacks it into `~/.cache/appimage-run/<sha256>` the
  first time and runs it in an FHS sandbox (bubblewrap); `test.sh` checks that
  path on such a host. The flake is NixOS's own way.
- **Size**: 146 MiB (491 MiB unpacked). A DwarFS image, as quick-sharun's
  appimagetool makes, was 133 MiB; squashfs costs those 13 MiB so that
  `appimage-run`, AppImageLauncher and appimaged can open it. The biggest parts,
  unpacked: intel-media-driver's `iHD` (40 MiB), Mesa's libgallium (36 MiB),
  ICU's data (32 MiB, for libxml2 and raptor2), the Vulkan drivers (51 MiB),
  x265 (21 MiB, ffmpeg's), libavcodec (20 MiB), Adwaita's icons (15 MiB) and
  GTK (13 MiB).
- The runtime says "failed to utilize FUSE during startup! Trying to extract
  and run..." on stderr each time it extracts, and sharun warns "Cannot find CA
  Certificates in host!" where there is no CA bundle.
- No update information (zsync) yet: that comes with the release job. x86_64
  only.
