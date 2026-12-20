# Packaging

- `appimage/`: the AppImage, built and tried in docker (its README).
- `aur/`: the AUR's PKGBUILDs, `qrec`, which builds the release's source
  tarball with makepkg, and `qrec-git`, which builds main's git with the
  same recipe; `test.sh`, which builds them and tries them in docker, and
  `publish.sh`, with which the maintainer publishes them by hand (its
  README).
- `deb/`: the .deb for Ubuntu 26.04 and newer and Debian testing, built in
  docker from the source tarball and tried there with apt (its README).
- `distros/`: the packages that build Qrec and that it runs with on Arch,
  Debian testing and Ubuntu 26.04, which README.md quotes, and `check.sh`,
  which builds and checks Qrec there in docker (its README).
- `source-tarball.sh`: the source tarball with every crate vendored (below).

The Nix package is `flake.nix`'s. `.github/workflows/packages.yml` makes
the AppImage, the .deb and the source tarball, tries both packages, and
attaches all three to a release; `.github/workflows/distros.yml` runs
`distros/check.sh`, and `.github/workflows/aur.yml` `aur/test.sh`.

## The source tarball

Each release has `qrec-<version>-vendored.tar.xz` and its `.sha256`: the
tag's source with every Rust crate Qrec builds with, so that it builds
with no network, as the .deb and the AUR package do:

```sh
sha256sum -c qrec-0.3.0-vendored.tar.xz.sha256
tar -xf qrec-0.3.0-vendored.tar.xz && cd qrec-0.3.0
cargo build --frozen --release      # target/release/qrec
```

GTK, GStreamer and the rest still come from the system (README.md's "From
source" lists them), and `data/install.sh` installs what goes next to the
binary, as from a checkout. The tarball holds:

- the tag's tracked files (`git archive`), but these, which nothing builds,
  tests or installs Qrec from:
  - `design/`, the design boards and their exports (52 MB, most of the
    repository), and `DESIGN-assets/`, the images the boards show (1.1 MB).
    The tests that compare the theme tokens, the art and the icons with
    `design/` skip themselves without it, as in the Nix package, whose
    source leaves it out too;
  - `.claude/`, `.agents/` and `.impeccable/`, the coding assistants' skills
    and notes for the design work (2.2 MB, most of it the impeccable skill,
    a third party's, under Apache-2.0);
- `vendor/`: every crate `Cargo.lock` names, 298 from crates.io, as `cargo
  vendor --locked --versioned-dirs` copies them, each with the
  `.cargo-checksum.json` cargo checks as it builds. cargo vendor takes the
  crates of every platform, so Windows' are there too: 95 of the 240 MB
  unpacked, about 7.5 MB of the tarball;
- `.cargo/config.toml`, cargo vendor's source replacement: crates.io's
  crates come from `vendor/`.

It is 21 MB (December 2026), about 240 MB unpacked. Its first header
names the commit it was made from, as `git archive`'s tarballs do: `xz -dc
qrec-0.3.0-vendored.tar.xz | git get-tar-commit-id` prints it, and tar
skips it.

### Make it

In the dev shell (`nix develop`, or direnv):

```sh
packaging/source-tarball.sh                # HEAD's, in tmp/source/out/
packaging/source-tarball.sh v0.3.0         # a release's: its Cargo.toml must say 0.3.0
packaging/source-tarball.sh v0.3.0 ~/out   # into another folder
```

It takes about a minute, most of it xz on one CPU, and prints the
tarball's path last. Uncommitted changes are never in it: it is a
revision's. cargo vendor downloads the crates (about 50 MB, the first
time) into `tmp/source/cargo-home/` (under `QREC_SOURCE_DIR`, default
`tmp/source`; about 300 MB with them unpacked), a cargo home of the
script's own where nothing is built, so what it copies is what crates.io
serves. Nothing is compiled. Before it writes the files, the script
unpacks the tarball and checks it: one top folder, none of the folders it
leaves out nor `target/`, `tmp/` or `.git`, and, with an empty cargo home,
`cargo metadata` and `cargo fetch --frozen` find every crate there.

### The same bytes from the same revision

The same revision gives the same tarball with the same cargo, GNU tar and
xz: names sorted, every file dated the commit's time, owner and group 0,
modes 644 or 755, no atime or ctime, and xz -6 on one thread (`-T1`, whose
output doesn't depend on the CPU count). The dev shell's three are the
flake's nixpkgs' (cargo 1.95.0, GNU tar 1.35 and xz 5.8.3 with the
`flake.lock` of December 2026), and CI takes them from it too:

```sh
nix shell --inputs-from . nixpkgs#cargo nixpkgs#gnutar nixpkgs#xz \
  --command packaging/source-tarball.sh v0.3.0
```

So a release's tarball can be checked: in a checkout of its tag, make it
with that command (or the script in that checkout's dev shell) and run
`sha256sum -c` on the release's `.sha256` in `tmp/source/out/`. Another
`flake.lock` can bring another cargo or xz, and with them other bytes (or
a recipe that breaks), so a change to it runs CI's job too (below).
Running a tag's workflow again makes the same bytes, which the release job
uploads again unchanged; a tag moved to another commit makes another
tarball.

### In CI

`packages.yml`'s `source` job runs the script, as above, on every run of
the workflow: pushes to main and distribution-work and pull requests that
change what it builds (this script among them), `v*` tags, and runs by
hand. The tarball and its `.sha256` are the run's `qrec-source` artifact,
which the `deb` job builds the .deb from. At a `v*` tag the job makes the
tag's tarball, and the release job, which waits for it, the AppImage and
the .deb, attaches them all, with their checksums, to the tag's release.
