# Releasing Qrec

A release is an annotated tag `vX.Y.Z` on `main`. The tag's run of
`.github/workflows/packages.yml` builds the packages, tries them, and
attaches them to a draft GitHub release with the CHANGELOG's notes; the
maintainer checks the draft, publishes it, and then publishes the AUR
packages by hand. The Nix flake needs nothing more: the tag is its release.
`packaging/README.md` lists each package's scripts, tests and CI jobs.

A patch (0.2.1) brings fixes alone. A minor version brings new features or
a change people must know about before they update: 0.2.0 brought a new
project file version (`qrec.json` v2, which 0.1.0 refuses), 0.3.0 new
packages and a new license.

Below, `X.Y.Z` is the new version and `OLD` the one before it. Run the
commands in a checkout of `main`, in the dev shell (`nix develop`) where
they need cargo.

## 1. The notes

One commit, `changelog: …` (0.2.1's was `changelog: the scene menu fix for
0.2.1`): CHANGELOG.md's `## Unreleased` becomes the release's notes, as
0.2.0's are. Under the header, one line on what the release is; then
`### Get it`, which names every package; `### Before you update` when an
update asks something of the user (a new project file version, say); then
the `### New`, `### Changed` and `### Fixed` the work added as it landed,
read again as notes for people who use Qrec. The release job puts this
section on the release's page, so it is what people read there.

`### Get it`, with the release's version:

```markdown
### Get it

- **The AppImage**, `Qrec-X.Y.Z-x86_64.AppImage`: `chmod +x` it and run
  it, on any x86_64 distribution. The `.sha256` file is its checksum, and
  `.build.txt` lists what it was built from.
- **The .deb**, `qrec_X.Y.Z-1_amd64.deb`, for Ubuntu 26.04 and newer and
  Debian testing: `sudo apt install ./qrec_X.Y.Z-1_amd64.deb`. Its
  `.sha256` and `.build.txt` are as the AppImage's.
- **The AUR**, for Arch Linux: `paru -S qrec`, or `makepkg -si` in a clone
  of `https://aur.archlinux.org/qrec.git`, builds this release on your
  machine; `qrec-git` builds main.
- **Nix**: `nix run github:luizcarlos1405/qrec/vX.Y.Z`, or
  `nix profile install github:luizcarlos1405/qrec/vX.Y.Z`. In a NixOS
  flake, the input is `qrec.url = "github:luizcarlos1405/qrec/vX.Y.Z";`.
- **The source**, `qrec-X.Y.Z-vendored.tar.xz`, with every crate Qrec
  builds with: `cargo build --frozen --release` in its folder, with the
  packages the README's "From source" lists. The `.sha256` file is its
  checksum.
```

## 2. The release commit

One commit, `release: X.Y.Z, dated YYYY-MM-DD`, which changes:

- `Cargo.toml`: `version` under `[workspace.package]`; then
  `cargo update --workspace`, which changes only Qrec's own crates in
  `Cargo.lock`. The .deb takes its version from here (`packaging/deb/build.sh`
  writes its `debian/changelog`), and so do the AppImage's and the
  tarball's file names.
- `flake.nix`: the package's `version`.
- `README.md`: every release asset's name and the tag, which name `OLD`
  until this commit: the AppImage's file in The AppImage (four times), the
  .deb's in The .deb (twice), the flake's tag in With Nix (twice), and the
  source tarball's in "From source" (once). The License's "Releases up to
  0.2.1 were under the MIT license" stays as it is.
- `data/com.rsensato.qrec.metainfo.xml`: a `<release version="X.Y.Z"
  date="YYYY-MM-DD">` with a one-sentence description, first in
  `<releases>` (newest first).
- `packaging/aur/qrec/PKGBUILD` and `packaging/aur/qrec-git/PKGBUILD`:
  `pkgver=X.Y.Z`, with `pkgrel=1` as always here. `package_data`'s
  `the_aur_package_builds_the_release_tarball` and
  `the_aur_git_package_builds_main_with_qrecs_recipe` fail until both say
  the workspace's version.
- `CHANGELOG.md`: `## Unreleased` becomes `## X.Y.Z (YYYY-MM-DD)`, the
  header the release job looks for.

Nothing else names the release. The other versions in the repository are
made-up examples (the tests' `0.1.0` paths, the comments'
`v0.2.1-19-g46f182a`), dated records (`packaging/`'s READMEs) or the
license's history ("Releases up to 0.2.1", in README and the .deb's
`copyright`). Then `git grep -nF OLD README.md` finds none of README's
names and tags (only the License's line, when `OLD` is 0.2.1), and
`cargo nextest run -p qrec-gui --test package_data` passes.

## 3. The gate

`scripts/check-full` on the release commit: every test suite, both
renderers, the scales, the probes and `nix build`, whose own build
validates the metainfo (`appstreamcli validate`). With one nested case at
a time it takes over two hours (134 minutes for 0.2.0), so run it detached
from the terminal, which can then close, and read its summary in
`tmp/check-full/<date>/summary.txt`:

```sh
mkdir -p tmp
QREC_NESTED_THREADS=1 setsid nohup scripts/check-full \
  > tmp/check-full.out 2>&1 < /dev/null &
```

A patch with one small fix can take a lighter gate, as 0.2.1 did:
`scripts/check-quick` with the fix's GUI suites on the fix, then
`nix build` of the release commit.

The packages' own builds and tries run in CI at the tag (below). To run
one here first, in docker, each about 10 minutes at 3 CPUs (more when it
first makes its image):
`packaging/deb/build.sh && packaging/deb/test.sh ubuntu:26.04`,
`packaging/aur/test.sh qrec`, `packaging/appimage/build.sh &&
packaging/appimage/test.sh`, `packaging/distros/check.sh ubuntu:26.04`.

## 4. Push main, then the tag

```sh
git push origin main
git tag -a vX.Y.Z -m "Qrec X.Y.Z"
git push origin vX.Y.Z
```

The tag is annotated, as every release's is: qrec-git's `pkgver()` runs
`git describe`, which takes annotated tags only.

Pushing `main` starts runs of its own: `packages.yml` (whose release job
runs only at a tag), and, as the release commit changes `Cargo.toml` and
the PKGBUILDs, `aur.yml` and `distros.yml`. No release waits for those
two, but they are the first builds of the AUR packages and of a source
build at the new version: worth a look before publishing.

## 5. What the tag's run makes

`packages.yml` at `vX.Y.Z`:

- `appimage`: `packaging/appimage/build.sh` makes `Qrec-X.Y.Z-x86_64.AppImage`
  (the version is `Cargo.toml`'s; a build of anything but the tag `vX.Y.Z`
  adds the commit's hash), and `packaging/appimage/test.sh` tries it in
  Ubuntu 24.04, Debian 13, Fedora and Arch containers.
- `source`: `packaging/source-tarball.sh vX.Y.Z` makes
  `qrec-X.Y.Z-vendored.tar.xz` of the tag, with the flake's cargo, GNU tar
  and xz; the tag's `Cargo.toml` must say `X.Y.Z`.
- `deb`: `packaging/deb/build.sh` builds `qrec_X.Y.Z-1_amd64.deb` from
  that tarball, with `qrec-core`'s tests (it stops if the tag isn't `v`
  and `Cargo.toml`'s version), and `packaging/deb/test.sh` installs it
  with apt in Ubuntu 26.04, with and without its Recommends, and tries
  it.
- `deb on debian:testing` and `deb on ubuntu:rolling` try the same .deb
  there. No release waits for them, and their failure doesn't fail the
  run: those images change every day.
- `release`, once `appimage`, `source` and `deb` have passed: when the tag
  has no release yet, it makes a draft, "Qrec X.Y.Z", whose notes are
  CHANGELOG.md's `## X.Y.Z (…)` section; then it uploads every file to it
  with `--clobber`:
  - `Qrec-X.Y.Z-x86_64.AppImage`, `.sha256`, `.build.txt`;
  - `qrec_X.Y.Z-1_amd64.deb`, `.sha256`, `.build.txt`;
  - `qrec-X.Y.Z-vendored.tar.xz`, `.sha256`.

If a job fails, nothing is attached. Fix it on `main` and move the tag to
the fix (below; nothing is published yet, so only the tag moves), or run
the tag's workflow again when the failure wasn't Qrec's.

## 6. Check the draft

On the draft's page, the notes and eight files, as above. Then the files
themselves:

```sh
gh release download vX.Y.Z --dir tmp/release-X.Y.Z
chmod +x tmp/release-X.Y.Z/Qrec-X.Y.Z-x86_64.AppImage   # downloads lose the bit
(cd tmp/release-X.Y.Z && sha256sum -c ./*.sha256)
xz -dc tmp/release-X.Y.Z/qrec-X.Y.Z-vendored.tar.xz | git get-tar-commit-id
git rev-parse 'vX.Y.Z^{commit}'              # the same commit
```

The tarball can also be made again here, byte for byte, with the flake's
tools (`packaging/README.md`, "The same bytes from the same revision"):

```sh
nix shell --inputs-from . nixpkgs#cargo nixpkgs#gnutar nixpkgs#xz \
  --command packaging/source-tarball.sh vX.Y.Z
(cd tmp/source/out &&
  sha256sum -c ../../release-X.Y.Z/qrec-X.Y.Z-vendored.tar.xz.sha256)
```

CI tried the AppImage and the .deb before attaching them, and the files
on the draft are those bytes. `packaging/deb/test.sh
tmp/release-X.Y.Z/qrec_X.Y.Z-1_amd64.deb debian:testing` and
`packaging/appimage/test.sh tmp/release-X.Y.Z/Qrec-X.Y.Z-x86_64.AppImage`
try them again here, from this checkout of the tag. Also read the result
of the two .deb jobs no release waits for.

## 7. Publish

Publish the draft on its page, or `gh release edit vX.Y.Z --draft=false`.
It becomes the latest release, which README's download links open, and
its files can then be downloaded without signing in, as `publish.sh`
does next.

## 8. The AUR

The maintainer publishes the AUR packages from their own machine with
their own AUR key (packaging/aur/README.md, "Publishing"); no CI job holds
a key or publishes. From `main`'s tip with the tags fetched:

```sh
git switch main && git pull --tags
packaging/aur/publish.sh --dry-run qrec qrec-git
packaging/aur/publish.sh qrec qrec-git
```

For qrec it downloads the release's `qrec-X.Y.Z-vendored.tar.xz` and its
`.sha256` (so the release must be published first), checks that the
tarball names the tag's commit, puts its sha256 in the PKGBUILD, takes the
pkgrel from the AUR (1 for a new version), builds and tries those exact
files with `packaging/aur/test.sh --from` (about 10 minutes), and pushes
them, with the `.SRCINFO` the build wrote, once you type the line it asks
for. It needs git, ssh, docker, curl and xz.

qrec-git's first push, at 0.3.0, makes it on the AUR (`addpkg:`). After
that it needs a push only when its recipe changed since its last one: the
release commit's `pkgver` alone is no change, and `publish.sh` says there
is nothing to push for it.

Then the AUR's page shows the new version
(`https://aur.archlinux.org/packages/qrec`), and `paru -S qrec` on an
Arch machine builds it.

## 9. Nix

The flake needs nothing: `github:luizcarlos1405/qrec/vX.Y.Z` is the
release. A NixOS configuration that takes Qrec from a tag (README, With
Nix) moves its input to the new one, then:

```sh
nix flake update qrec
```

and rebuilds.

## A fix in a released version: moving the tag

The maintainer has moved a release's tag to a later commit once, to put a
small fix into 0.2.0 the day it came out. Only a tag moves, never a
branch: `main` is never force-pushed.

1. The fix, with its line in the release's CHANGELOG section, committed
   on `main` and pushed. Its checks: `scripts/check-quick` with its GUI
   suites (0.2.0's fix needed no second check-full).
2. The tag, moved to it:

   ```sh
   git tag -f -a vX.Y.Z -m "Qrec X.Y.Z" <commit>
   git push --force origin vX.Y.Z
   ```

3. The tag's run builds everything again and uploads it with `--clobber`.
   A published release keeps its page and notes (the job makes a draft
   only for a tag without a release), and gets a new AppImage and a new
   .deb under the same names, and the new commit's tarball, whose bytes
   and `.sha256` are new.
4. The AUR: `packaging/aur/publish.sh qrec` again, as soon as the tag's
   run has uploaded: until it pushes the new sum, the AUR's PKGBUILD has
   the old one, and qrec fails makepkg's checksum for anyone without the
   old tarball cached. The tarball's new sum is a new recipe at the same
   version, so it pushes the AUR's pkgrel + 1, and the PKGBUILD's local
   name for the tarball, which has the pkgrel, makes makepkg and the AUR
   helpers download it again instead of checking the new sum against a
   cached copy of the old one.
5. Nix: `nix flake update qrec --refresh` where a configuration takes the
   tag: it moved, and `--refresh` makes Nix look it up again instead of
   using what it cached.

The .deb keeps its version, `X.Y.Z-1`, so apt takes the new file for the
one it has installed already: `sudo apt install --reinstall
./qrec_X.Y.Z-1_amd64.deb` replaces it. With the .deb and the AUR package
in every release, a new patch release (X.Y.Z+1) is often simpler than a
moved tag.

## Once

Before the first release with the AUR packages (0.3.0), the maintainer
sets up, on their machine (packaging/aur/README.md, "Once", has the
commands):

- an AUR account, and an SSH key for it alone, its public half in the
  account;
- `~/.ssh/config`: that key for `aur.archlinux.org`, as user `aur`;
- the AUR's host key in `~/.ssh/known_hosts`, checked against the
  fingerprints on the AUR's home page (`publish.sh` checks it too);
- git's `user.name` and `user.email`, which the AUR's commits show.

The first push of each package makes it on the AUR, with that account as
its maintainer (`publish.sh` says `addpkg:`); qrec-git can go before the
first release with a vendored tarball, qrec only with it. GitHub needs
nothing for the AUR: no secret, no environment. The maintainer's name and
address are public in the PKGBUILDs' first line and in the .deb's
`Maintainer` field, which `package_data` keeps the same.

## On real desktops

The containers that try the packages (`packaging/*/test.sh`,
`packaging/distros/check.sh`) have no display, portal, PipeWire, sound
server or GPU. Before the first release of a new package, and after a
change to what a package installs Qrec with (its dependencies, its
launcher, the GPU or GStreamer setup), try it on a real session, as a
user installs it:

- `qrec doctor`: every check passes but those of hardware the machine
  doesn't have;
- a screen through the portal: `qrec scene layer add screen --output
  <name>`, `qrec record start`, the portal's picker, `qrec record stop`;
  a second take starts without the picker (the restore token);
- a mic and system audio (`qrec scene audio add mic`, `qrec scene audio
  add system`), heard in the export;
- on an Intel or AMD GPU, `qrec doctor` says that the VA-API encoder
  records, and a take records with it (a VM's virtual GPU has no VA-API
  encoder: this needs real hardware);
- the window from the app launcher (its entry and icon), and its log's
  `renderer:` line: GL, naming the GPU (not llvmpipe);
- an export, its Open file and Open folder, and a frame's Copy image;
- removing the package, which leaves the projects.

For 0.3.0, the first release with them: the .deb on an Ubuntu 26.04
desktop (GNOME) and the AUR's qrec on an Arch desktop, besides niri, the
one session Qrec has been tested on so far (README, Manual checks on
niri). The AUR has qrec only once `publish.sh` has pushed it, after the
release is published (§8), so try the files it would push first: with
the draft's tarball and its `.sha256` from §6,
`packaging/aur/publish.sh --dry-run --tarball
tmp/release-X.Y.Z/qrec-X.Y.Z-vendored.tar.xz qrec` renders them in
`tmp/aur/publish/qrec/files/` (the PKGBUILD with the tarball's sum, and
the tarball under the local name its source gives it), and `makepkg -si`
in a copy of that folder, on the Arch desktop, builds and installs the
package as the AUR's files will.
