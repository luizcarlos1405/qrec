# Qrec on the AUR

Qrec has two packages in the Arch User Repository. makepkg builds the
binary on the user's machine, against Arch's GTK, libadwaita, GStreamer
and GES, and it runs with Arch's ffmpeg, GStreamer plugins and `pactl`,
which pacman installs with it:

- `qrec`, the latest release, from its vendored source tarball;
- `qrec-git`, the tip of main, from the repository's git (below).

With an AUR helper, or by hand:

```sh
paru -S qrec                     # or yay -S qrec; qrec-git for main
git clone https://aur.archlinux.org/qrec.git && cd qrec && makepkg -si
```

Building it takes about 7 minutes on 3 CPUs, 4 of them for the core's
tests (`makepkg --nocheck` skips them), and Arch's Rust (about 600 MiB),
which `makepkg -s` installs.

`qrec/PKGBUILD` and `qrec-git/PKGBUILD` are the packages' recipes, the
same but for where the source comes from. The AUR's copy of each is this
folder's file with the AUR's pkgrel, qrec's with the release tarball's
sha256 in place of its one `'SKIP'` and qrec-git's with the version of the
commit it was published from, and with the `.SRCINFO` makepkg writes from
it and `LICENSE`. Change them here, never on the AUR: `publish.sh` makes
the AUR's copies from these (Publishing, below). The release commit sets
the `pkgver` of both with Cargo.toml's version, and their `pkgrel` stays 1
here; the repository has no `.SRCINFO`.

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

### qrec-git

`qrec-git` is qrec's recipe on main: its lines from `pkgdesc` to `options`
(what it is and what it depends on) and its build(), check() and package()
are qrec's, as written, which `package_data` checks. What differs:

- **source**: `qrec::git+https://github.com/luizcarlos1405/qrec.git`,
  main's tip when makepkg runs, cloned into `src/qrec/`; its sum is
  `SKIP`, as a git source's is.
- **pkgver()**: `git describe --long --abbrev=7` of it, made a pkgver: the
  last release's tag, the commits since and the commit's hash, so
  `v0.2.1-19-g46f182a` gives `0.2.1.r19.g46f182a`, newer than 0.2.1 and
  older than 0.2.2 for pacman. The release tags are annotated, which plain
  `git describe` wants.
- **prepare()**: `cargo fetch --locked --target host-tuple`, Arch's Rust
  template: every crate `Cargo.lock` names, for this machine, from
  crates.io, so that build() and check() run `--frozen` and offline, as
  qrec's do with the tarball's `vendor/`.
- **makedepends**: git, with cargo. **provides** `qrec=$pkgver`, so that
  what depends on qrec takes it, and **conflicts** with `qrec`: both
  install `/usr/bin/qrec`. Its license texts go in
  `/usr/share/licenses/qrec-git/`, as package() gives install.sh
  `$pkgname`.
- **pkgver** in this folder's file is the workspace's, as qrec's; makepkg
  writes pkgver()'s in its place as it builds, and the AUR's copy has the
  one of the commit `publish.sh` published it from.

## What it depends on, and why

Both packages depend on the same. Together, `depends` and `optdepends`
are the Arch run list of README's source build
(`packaging/distros/arch-run.txt`), the libraries Qrec links that namcap
finds and the list doesn't name, and the hicolor icon theme.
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
| makedepends | git | qrec-git's: makepkg clones its source |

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
`/usr/share/licenses/qrec/` (`qrec-git/` for qrec-git): Arch keeps a
package's licenses under its name, and namcap wants a file there for each
license Arch doesn't ship in `/usr/share/licenses/spdx/` (OFL-1.1, ISC
and MIT), so package() gives install.sh the package's name as the license
folder, instead of its default `qrec/` and `qrec-fonts/`.

The files of this folder are 0BSD, as the AUR asks of what it hosts: the
PKGBUILDs say so in their second line (`SPDX-License-Identifier`), and
`LICENSE` is the text the AUR's copies carry.

## Try it

```sh
packaging/aur/test.sh            # every package: qrec, then qrec-git
packaging/aur/test.sh qrec-git
packaging/aur/test.sh --from DIR qrec    # DIR's files, as they are
```

The host needs docker, and for qrec the dev shell's cargo, GNU tar and
xz, which make the tarball (`nix develop`). For each package, `test.sh`
renders the PKGBUILD as the AUR's copy is, with this checkout's source:

- qrec: `packaging/source-tarball.sh` makes the vendored tarball of HEAD
  (or, when tracked files changed, of the files as they are: `git stash
  create`), its sha256 takes the place of the PKGBUILD's `'SKIP'`, and the
  tarball goes next to the PKGBUILD under the name its source gives it.
  makepkg finds it there and downloads nothing, so nothing comes from
  GitHub and a version that isn't released yet builds.
- qrec-git: the PKGBUILD as it is, and next to it `qrec.git`, a bare
  repository with HEAD (or `git stash create`'s commit, as for qrec) as
  its main, and every tag. makepkg's git takes the PKGBUILD's git source
  from there (`url.<qrec.git>.insteadOf`, in the config file
  `MAKEPKG_GIT_CONFIG` names: makepkg's git reads no `~/.gitconfig`), so
  makepkg clones and describes this checkout's commit as it would GitHub's
  main, and the commit needn't be pushed. The crates come from crates.io,
  in prepare().

With `--from DIR`, DIR holds the files as the AUR will have them (a
PKGBUILD, and for qrec the tarball under its source's name), and test.sh
tries them as they are, with `qrec.git` for qrec-git: `publish.sh` tests
what it would push this way. Then two containers of today's
`archlinux:latest` run these steps, in `summary.txt`:

1. `deps`, `builder`: `pacman -Syu` with base-devel and namcap, and an
   unprivileged user (makepkg refuses root) who may run pacman through
   sudo;
2. `srcinfo`: `makepkg --printsrcinfo`, the `.SRCINFO` the AUR shows;
   `namcap-pkgbuild`: namcap on the PKGBUILD, no error or warning;
3. `makepkg`: `makepkg --syncdeps`, the dependencies from Arch's
   repositories, then build(), check() and package(); no source may be
   downloaded (qrec-git's prepare() fetches the crates). For qrec-git,
   makepkg must have built `qrec.git`'s commit, and pkgver() given the
   version of its `git describe`;
4. `namcap-package`: namcap on the package, no error and no warning but
   those `test.sh` explains (below);
5. in a fresh container, `install`: `pacman -U`, as people install what
   they built; `version`: pacman has the package's version, and `qrec
   --version` the Cargo.toml's;
6. `files`: `/usr/bin/qrec` and every file `data/install.sh` installs are
   the package's, and what install.sh makes of the source makepkg built
   (this checkout's, or with `--from` the PKGBUILD's) byte for byte, the
   fonts' sums that source's `data/fonts/SHA256SUMS`'s, and the package
   has no other file; `ldd`: the binary's libraries are all there;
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
screenshot), the rendered PKGBUILD and its source (the tarball, or
`qrec.git`) to `tmp/aur/<package>/in/`, the tarballs to
`tmp/aur/source/`, and pacman's downloads, which both containers use, to
`tmp/aur/pacman-cache/` (`QREC_AUR_DIR`, default `tmp/aur`). Containers
run at `nice 19` on at most `JOBS` CPUs (default 3; cargo's jobs too) and
12 GB, see this checkout read-only, and get no device, display, session
bus or sound server. A failed step fails its package and prints the end
of its log, and the script exits 1 if a package failed. A run takes about
10 minutes a package, most of it the build. The checks hold the package
to this checkout (`DOCTOR_OK`, `DENIED`, the steps' commands), and its
files to its own source.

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
mesa` (above). For qrec, makepkg warns `Package contains reference to
$srcdir`: the vendored crates' panic messages name their source files by
the build folder's path, as in most Rust packages. qrec-git's crates are
in cargo's home, outside it, and it doesn't warn there. And Arch's cargo
1.100 warns that no crate uses `[workspace.package]`'s `repository` and
`authors`.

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

`test.sh qrec-git` the same day, with the commit that added it (pkgver
`0.2.1.r20.g` and its hash): every step passed, in 8m42s. makepkg cloned
the commit from the checkout's export, and pkgver() gave its describe;
prepare() fetched 257 crates from crates.io (Cargo.lock's other 41 are
for other platforms); build() took 2m56s and check() 3m52s, with the
same 914 tests. The package is 8.1 MiB and installs 19.5 MiB, `provides`
`qrec=` its version, and the try found what qrec's did.

`publish.sh --dry-run --tarball` with that commit's tarball, for qrec and
qrec-git, then ran to its end: the AUR had neither package yet (its
anonymous clones were empty), `test.sh --from` passed on the exact files
of each (8m39s and 8m48s), and it showed the two `addpkg:` commits with
the `.SRCINFO` the build wrote, and pushed nothing.

## In CI

`.github/workflows/aur.yml` runs `test.sh` for each package (a matrix of
two, `qrec` and `qrec-git`) on 4 CPUs, with qrec's tarball made from the
flake's cargo, GNU tar and xz, as the release's is (`nix shell
--inputs-from .`), and qrec-git's `qrec.git` from the checkout, which has
the whole history and the tags. The summary is the job's, and
`tmp/aur/<package>/out/` its `qrec-aur-<package>` artifact. It runs on
pushes to main and distribution-work and pull requests that change what
it builds or checks (this folder, the tarball's script, `data/`,
`crates/`, the Cargo manifest and lock, `LICENSE`, which package()
installs, `flake.lock`, whose nixpkgs has the tools that make the
tarball, the Arch lists, `packaging/distros/check.sh` and
`packaging/deb/test.sh`, whose steps it runs, and the workflow), every
Monday, as Arch changes every day, and by hand. It only tests: it has no
secret and no environment, and no release waits for it. The maintainer
publishes to the AUR by hand (below), and `publish.sh` refuses to run
where `CI` or `GITHUB_ACTIONS` is set.

## Publishing

The maintainer publishes both packages from their own machine, with their
own AUR account and SSH key, by running `packaging/aur/publish.sh`. GitHub
has no AUR key and no job that publishes. The script never reads a key
(git's ssh does, with your setup), never force-pushes, and pushes only
what you confirm by typing it.

```sh
packaging/aur/publish.sh --dry-run qrec qrec-git   # all of it but the push
packaging/aur/publish.sh qrec                      # qrec, at a release
packaging/aur/publish.sh --dry-run --tarball FILE qrec
```

For each package, in the order given, it:

1. renders the AUR's copy in `tmp/aur/publish/<package>/files/`. For qrec
   it downloads the `v<pkgver>` release's `qrec-<pkgver>-vendored.tar.xz`
   and its `.sha256`, which must agree, checks that the tarball's first
   header names the tag's commit (source-tarball.sh writes it there), and
   puts its sha256 in place of the `'SKIP'`. For qrec-git, the pkgver is
   HEAD's, as pkgver() makes it;
2. clones the package's AUR repository
   (`ssh://aur@aur.archlinux.org/<package>.git`), with your ssh setup,
   into a temporary folder there, and takes the pkgrel from its
   `.SRCINFO`: 1 for a new pkgver, the AUR's + 1 when the recipe changed
   at the same pkgver. The recipe is the PKGBUILD but its pkgver and
   pkgrel lines, and `LICENSE`. When the AUR has it already, there is
   nothing to push and it stops there, so running it again is safe. A new
   commit alone is no reason to push qrec-git: makepkg builds main's tip
   whatever the AUR's pkgver says;
3. runs `test.sh --from` on exactly those files, about 10 minutes. Its
   build container writes the `.SRCINFO` (`makepkg --printsrcinfo`) that
   goes with them, which must name the package, its version and qrec's
   tarball and sum, or qrec-git's git source;
4. commits `PKGBUILD`, `.SRCINFO` and `LICENSE` to the clone, as its only
   files, with your git identity (`upgpkg: qrec 0.3.0-1`, or `addpkg:`
   for the first), shows the commit, and pushes it to the AUR's master
   once you type `push qrec 0.3.0-1` on the terminal. Anything else, or no
   terminal, pushes nothing.

It publishes HEAD's PKGBUILDs, with no tracked file changed. A real run
also wants HEAD on GitHub's main, with main's `packaging/aur/`, and for
qrec the release's tag here (`git fetch --tags`): the AUR's copies are
made of what the repository has. A package that fails doesn't stop the
next, and the script then exits 1.

`--dry-run` does all of it but the push, and reads the AUR anonymously,
over https: when it can't, it stops, saying so, with nothing pushed. A dry
run notes what a real run would refuse (a HEAD that isn't main's, a
tarball of another commit than the tag's) and goes on, and its
`--tarball FILE` takes FILE and `FILE.sha256` as they are: the ones
`packaging/source-tarball.sh` makes of a release commit before it is
tagged, say. In a real run, `--tarball` saves the download, and FILE must
be the release's asset: the release's `.sha256` checks it.
`QREC_AUR_REMOTE` replaces the AUR's base URL (`file://` bare
repositories try the pkgrel rules without the AUR), and `JOBS` caps the
test's CPUs.

### Once

1. An AUR account (https://aur.archlinux.org/register), and an SSH key for
   it alone, whose public half goes in the account's "SSH Public Key":

   ```sh
   ssh-keygen -t ed25519 -f ~/.ssh/aur
   ```

   With a passphrase, ssh asks for it on the terminal when `publish.sh`
   clones and again when it pushes, unless your ssh-agent holds the key
   (`ssh-add ~/.ssh/aur` once a session).

2. In `~/.ssh/config`, so that git's ssh takes that key for the AUR:

   ```
   Host aur.archlinux.org
     IdentityFile ~/.ssh/aur
     User aur
   ```

3. The AUR's host key in `~/.ssh/known_hosts`, checked first. The AUR's
   home page lists its fingerprints at the bottom; on 2026-12-20 its
   Ed25519 key's was `SHA256:RFzBCUItH9LZS0cKB5UE6ceAYhBD5C8GeOBip8Z11+4`.
   `ssh aur@aur.archlinux.org help` shows the key's fingerprint and asks:
   paste the page's at the prompt, and ssh saves the key only if they are
   the same. Before it clones, `publish.sh` checks that known_hosts has
   the AUR's key and no other for the host (`AUR_FINGERPRINTS`, the
   page's three).
4. git's `user.name` and `user.email`, which the AUR's commits show.
5. The first push of a package makes it on the AUR, with your account as
   its maintainer: `publish.sh` says `addpkg:`. qrec waits for the first
   release with a vendored tarball, 0.3.0; qrec-git can go first.

### At a release

Once the release is published, with the vendored tarball and its
`.sha256` that packages.yml's release job attached (a draft's files can't
be downloaded without signing in), from main's tip (docs/RELEASING.md has
the whole release):

```sh
git switch main && git pull --tags
packaging/aur/publish.sh --dry-run qrec qrec-git
packaging/aur/publish.sh qrec qrec-git
```

qrec-git's first push, at 0.3.0, makes it (`addpkg:`); after that it
needs a push only when its recipe changed: the release commit's pkgver
alone isn't a change (`publish.sh` says there is nothing to push).
Between releases, a change to a PKGBUILD (an Arch package renamed, say)
is published once it is on main: qrec's at the release's pkgver, which
takes the AUR's pkgrel + 1. A tag moved to another commit gets a new
tarball and sum, and publishing qrec again gives it a new pkgrel, whose
local name makes makepkg download the new tarball.

## Maintainer

Luiz de Oliveira, in the PKGBUILD's first line in the AUR's usual form,
`<luizcarlos1405 at gmail dot com>`: the .deb's maintainer
(`package_data` checks that they agree).

## Known limits

- x86_64 only, as the AppImage and the .deb are.
- The first release with a vendored tarball is 0.3.0: until it is out,
  only `test.sh` builds qrec's PKGBUILD, and `publish.sh` can't publish
  it.
- `publish.sh` tries a release with the checkout's `test.sh` and the
  scripts whose steps it runs (`DOCTOR_OK`, `DENIED`), main's tip's: if
  main's checks have moved past what the release does, publish it from
  its tag (`git switch --detach v0.3.0`), which `publish.sh` takes as long
  as main's `packaging/aur/` is the tag's.
- `publish.sh`'s push is untried until the first one: its dry runs read
  the AUR anonymously, and its pkgrel rules ran on local bare
  repositories (`QREC_AUR_REMOTE`).
- Arch moves: a package rename or split (as gst-plugin-va's was) makes
  the package uninstallable until a pkgrel fixes its depends. The weekly
  CI run finds it.
- The notices of the Rust crates compiled into the binary aren't
  installed, as in every package so far: THIRD-PARTY.md names their
  licenses, and the tarball holds their texts.
