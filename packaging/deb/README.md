# The Qrec .deb

One `qrec_<version>-1_amd64.deb` for Ubuntu 26.04 and newer and Debian
testing. It is the release binary built against the distribution's GTK,
libadwaita, GStreamer and GES, and it runs with the distribution's ffmpeg,
GStreamer plugins and `pactl`, which apt installs with it:

```sh
sudo apt install ./qrec_0.3.0-1_amd64.deb
```

Use apt (or a software center that installs dependencies), not `dpkg -i`,
which installs none. To update, install the next release's .deb the same
way: there is no apt repository. `sudo apt remove qrec` removes it and
leaves your projects, settings and logs. On Ubuntu most of what it depends
on is in universe, which Ubuntu turns on by default.

## Build it

```sh
packaging/deb/build.sh                    # tmp/deb/out/qrec_<version>-1_amd64.deb
packaging/deb/build.sh --source FILE      # from a vendored tarball made already
packaging/deb/build.sh --builder          # only (re)make the builder image
```

It builds from the vendored source tarball, `qrec-<version>-vendored.tar.xz`
(`packaging/source-tarball.sh`, `packaging/README.md`), the bytes each
release attaches and the AUR package builds from. Without `--source` it
makes the tarball of HEAD into `tmp/deb/source/`, which needs the dev
shell's cargo, GNU tar and xz (`nix develop`). When tracked files changed
since HEAD, the tarball is of the files as they are (`git stash create`
makes them a commit that no branch holds); a new file is in it once
`git add` has it. `--source` takes a tarball made already, such as CI's
`source` job's, and then the host needs only docker, git, tar and xz. In a
checkout it must be HEAD's, since the .deb takes its version and date from
HEAD (below): the tarball names the commit it was made from (`git
get-tar-commit-id`), and `build.sh` refuses any other.

The first run makes the builder image, `qrec-deb-builder:<12 hex>`:
ubuntu:26.04 (a pinned digest, below) with dpkg-dev, debhelper, lintian and
xz-utils, then the Build-Depends of the tarball's `debian/control` (`apt-get
build-dep`, without Recommends). Its tag is a hash of the image, those
packages and `debian/control`'s source paragraph, so changing the
Build-Depends makes a new one, and changing the binary package's fields
doesn't. Then each build runs a container from it with no network
(`--network none`) that:

1. unpacks the tarball, copies its `packaging/deb/debian` to `debian/` and
   writes `debian/changelog`: one entry for this version, naming the
   Maintainer of `debian/control`, dated the commit's date (the time of
   the build when tracked files changed), which dates the .deb's files;
2. runs `dpkg-buildpackage -b`, so `debian/rules`: `cargo build --release
   --frozen --offline -p qrec` with Ubuntu's rustc and cargo, every crate
   from the tarball's `vendor/` (its `.cargo/config.toml`); `cargo test
   --release` of `qrec-core`, as the Nix package does
   (`DEB_BUILD_OPTIONS=nocheck` skips it); `data/install.sh` into the
   package, then `rm -r usr/share/licenses` (below);
   `desktop-file-validate` and `appstreamcli validate --no-net`; the
   changelog (`CHANGELOG.md` as `changelog.gz`), the docs, the stripped
   binary with no `-dbgsym` package, the library Depends
   (`dpkg-shlibdeps`), and xz members, not Ubuntu's default zstd, which
   Debian's lintian rejects;
3. checks the .deb: xz members; every file `data/install.sh` installs,
   byte for byte, but the license texts, and no `/usr/share/licenses`; the
   fonts against `data/fonts/SHA256SUMS`; the docs; the apt run list
   (`packaging/distros/apt-run.txt`, README's from-source list) in its
   Depends and Recommends; and `/usr/bin/qrec --version`, run there;
4. runs lintian (`--pedantic`), which fails the build on any error or
   warning that `debian/qrec.lintian-overrides` doesn't list with its
   reason.

Containers run at `nice 19` on at most `JOBS` CPUs (default 3) and 12 GB.
Everything goes under `tmp/deb/` (`QREC_DEB_DIR`), owned by you: `out/`,
which holds the last build's files only, none when it failed (but the
lintian report): the .deb, its `.sha256`, `.build.txt` (the version, the
tarball's sha256, the image, rustc and cargo, the package's fields and every
package of the builder) and `.lintian.txt`; `source/`, the tarball
`build.sh` made; `builder/`, the `debian/control` the builder image came
from. Nothing else is kept: with every crate vendored, Cargo downloads
nothing, and each build compiles from scratch.

On the dev machine, at 3 CPUs and `nice 19`, the builder image took 2m10s
to make (2.7 GB), and a build 10m20s: 50 s for the tarball, then in the
container 3m43s for `cargo build`, 5m16s for `qrec-core`'s tests (they
compile its dev-dependencies; `DEB_BUILD_OPTIONS=nocheck` skips them) and
under 30 s for the rest, the checks and lintian.

The version is the workspace's (`Cargo.toml`). A build of the tag
`v<version>` (in CI, `GITHUB_REF_NAME`) is `<version>-1`; any other commit
adds its date and hash after a `+`, so that it sorts after the release it
follows and before the next one: `0.2.1+git20261220.59f26e2-1`, and
`…59f26e2.dirty-1` when tracked files changed. In CI a tag that isn't
`v<version>` stops the build. The Debian revision stays `-1`: a fix to the
packaging alone waits for the next release.

### By hand

`debian/rules` needs no docker: in the unpacked tarball, on Ubuntu 26.04
or Debian testing with the Build-Depends installed,

```sh
cp -a packaging/deb/debian debian
# debian/changelog: one entry, as build.sh writes it
dpkg-buildpackage -b -us -uc            # ../qrec_<version>-1_amd64.deb
```

## What it depends on, and why

The library packages come from `dpkg-shlibdeps` (`${shlibs:Depends}`),
with the minimum versions Ubuntu 26.04's symbols files give, which Debian
testing meets: GTK 4.22, libadwaita 1.9, GStreamer and GES 1.24 and Pango
1.56 are also SPEC's floors (Cargo.toml's features). The rest is
`debian/control`'s, and together they are the apt run list of README's
source build plus the Intel VA drivers: `package_data` checks the control
file against `packaging/distros/apt-run.txt`, and the build checks the
.deb's fields.

| Field | Package | Why |
| --- | --- | --- |
| Depends | libadwaita-1-0, libges-1.0-0, libgtk-4-1, libgstreamer1.0-0, … | linked (`${shlibs:Depends}`); GES brings its `nle` and `ges` plugins |
| Depends | ffmpeg | exports, and `ffprobe` reads the takes |
| Depends | gstreamer1.0-gtk4 | `gtk4paintablesink`, the window's canvas |
| Depends | gstreamer1.0-libav | `avdec_h264`: the editor plays the takes |
| Depends | gstreamer1.0-pipewire | `pipewiresrc`: screens on Wayland |
| Depends | gstreamer1.0-plugins-base | compositor, videorate, videoconvertscale, app, audioconvert |
| Depends | gstreamer1.0-plugins-good | v4l2src, pulsesrc, ximagesrc, matroska, flac, level |
| Depends | gstreamer1.0-plugins-bad | h264parse, openh264 and the VA plugin (on Ubuntu in gstreamer1.0-plugins-extra, which it pulls in) |
| Depends | gstreamer1.0-plugins-ugly | x264enc: records on the CPU |
| Depends | pulseaudio-utils | `pactl` lists the mics and system audio; without it audio is off |
| Recommends | xdg-desktop-portal | screens on Wayland, with the desktop's backend |
| Recommends | wl-clipboard | `wl-copy` keeps a copied frame after Qrec quits |
| Recommends | va-driver-all | Intel's VA drivers (i965 and the free iHD), for recording and exporting on the GPU: Ubuntu's desktop doesn't install them (Kubuntu's and Xubuntu's do); Mesa's AMD driver comes with Mesa |
| Suggests | intel-media-va-driver-non-free | the iHD that encodes on Broadwell to Comet Lake, where the free one doesn't; Qrec uses i965 there |
| Suggests | pipewire-pulse \| pulseaudio | the sound server `pactl` talks to; every desktop has one |
| Suggests | xdg-desktop-portal-gnome \| -kde \| -wlr \| -hyprland | the desktop's ScreenCast backend (README's table) |

No relation has a version but the libraries': pulseaudio-utils has an
epoch on Ubuntu (1:17.0) and none on Debian. Left out on purpose:

- **The portal backends as Recommends.** Kooha and gnome-snapshot depend
  on `xdg-desktop-portal-gnome | xdg-desktop-portal-backend`; where no
  backend is installed, apt picks the first, which pulls in GNOME Shell,
  Nautilus and GDM (856 packages on Ubuntu). Desktops bring their own
  (ubuntu-desktop has -gnome, kubuntu-desktop -kde), and `qrec doctor`
  names the one that is missing.
- **`va-driver-all | va-driver`:** Mesa (mesa-libgallium) provides
  `va-driver`, so the alternative would never bring Intel's drivers.
- **gstreamer1.0-vaapi** (Qrec uses the `va` plugin), **gstreamer1.0-x**
  (`ximagesrc` is in -good, and libges-1.0-0 depends on -x),
  **v4l-utils** (nothing runs it), **niri** (`niri msg` matters on niri
  alone).

Debian's and Ubuntu's gstreamer1.0-plugins-bad ship GPU probers that can
stall GStreamer's plugin scan next to an NVIDIA GPU: `hip`, `nvcodec` and
`qsv`, with `vulkan` on Ubuntu and `msdk` on Debian. The package filters
nothing: Qrec's own runtime copy of the plugin folder leaves them out of
every scan (docs/ARCHITECTURE.md A§8.10).

## What it holds

- `/usr/bin/qrec`, stripped, with no wrapper;
- what `data/install.sh` installs: the desktop entry, the AppStream
  metainfo, the app icon (scalable, seven PNG sizes, symbolic) and the
  GUI's three fonts in `/usr/share/qrec/fonts`, where the window looks for
  them (`<exe>/../share/qrec/fonts`);
- `/usr/share/doc/qrec/`: `copyright`, `README.md.gz`, `THIRD-PARTY.md`,
  `changelog.gz` (`CHANGELOG.md`) and `changelog.Debian.gz`;
- `/usr/share/lintian/overrides/qrec`.

The .deb is 6.0 MiB (xz) and installs 19.7 MiB (its `Installed-Size`):
18.8 MiB of binary, 0.7 MiB of fonts.

## Licenses

`/usr/share/doc/qrec/copyright` (`debian/copyright`, DEP-5) holds every
license, Debian's place for them, so the build removes the
`share/licenses` that `data/install.sh` installs for the other packages.
It gives each file of the tarball its license: Qrec's,
`GPL-3.0-or-later`, with a pointer to `/usr/share/common-licenses/GPL-3`;
the fonts' `OFL-1.1`, with each font's copyright line; Lucide's `ISC and
Expat` (Debian's name for MIT) for the GUI's icons but the two that are
Qrec's own art; and, for `vendor/`, the crates' own licenses, which it
names without reproducing them (THIRD-PARTY.md). `package_data` checks it
against the repository's texts.

## Maintainer

Luiz de Oliveira <luizcarlos1405@gmail.com>, in `debian/control`'s
Maintainer field and in each `debian/changelog` entry `build.sh` writes. It
is public in every .deb.

## Pins

| What | Version | From |
| --- | --- | --- |
| The build image | ubuntu:26.04 of 2026-12-19 (26.04.1) | `UBUNTU_IMAGE`'s digest in `build.sh` |
| The Build-Depends | Ubuntu 26.04's, the day the builder image is made | `.build.txt` lists them |
| rustc and cargo | 1.93.1 (1.93.1ubuntu1) | Ubuntu 26.04 (`rust-version` is 1.92) |
| The crates | `Cargo.lock`'s | the tarball's `vendor/` |
| debhelper, lintian | 13.31ubuntu1, 2.129.0ubuntu2.2 | Ubuntu 26.04 |

The image is the 26.04 that ships the oldest libraries Qrec supports;
a new point release changes only the digest and its date.

## Known limits

- amd64 only, as the AppImage is x86_64 only. `Architecture: any` and
  `dpkg --print-architecture` leave room for arm64.
- No apt repository or PPA: apt doesn't update it.
- Debian testing moves: a library rename there (a transition like t64's)
  would make this .deb uninstallable, and would need a second build from
  debian:testing.
- No man page: `qrec --help` and `qrec <command> --help` cover every
  command (an override says so).
- The notices of the Rust crates compiled into the binary aren't
  reproduced, as in every package so far: the copyright file and
  THIRD-PARTY.md name their licenses, and the tarball holds their texts.
- A container can't show a real session: the portal, PipeWire, the sound
  server and VA encoding need a desktop or a VM.
