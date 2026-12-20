# Qrec from source on Arch, Debian testing and Ubuntu 26.04

The lists here are the packages README.md's "From source on Arch, Debian
testing or Ubuntu 26.04" installs: what builds Qrec (`*-build.txt`) and
what it runs with (`*-run.txt`), on Arch (`arch-*`) and on Debian testing
and Ubuntu 26.04 (`apt-*`, the same names on both). One name per line;
`#` starts a comment. A shell reads one with:

```sh
sed -e 's/#.*//' packaging/distros/apt-run.txt | tr -s ' \t' '\n' | sed '/^$/d'
```

`crates/qrec-gui/tests/package_data.rs` checks that README installs each
list as it is, and that every package `qrec doctor` tells these
distributions to install (`known_packages` in
`crates/qrec-core/src/platform.rs`) is in their run list. `check.sh`
checks the rest in the distributions themselves.

## Check it

```sh
docker pull ubuntu:26.04                            # the image CI starts from
packaging/distros/check.sh ubuntu:26.04             # one image
packaging/distros/check.sh                          # archlinux:latest, ubuntu:26.04, debian:testing in turn
QREC_DISTROS_KEEP=1 packaging/distros/check.sh archlinux:latest   # keep the build
```

The host needs docker, nothing else (no Nix shell). For each image a
container, which sees this checkout read-only, installs both lists of its
family (pacman for Arch, apt-get for the others, without recommends: the
lists must stand on their own), builds Qrec as README says and checks it.
The steps, in `summary.txt`:

1. `deps`: the lists, and jq (also ca-certificates and procps on apt).
2. `build`: `cargo build --release --locked`.
3. `install`: the binary in `/usr/local/bin` and `data/install.sh`'s files
   under `/usr/local` (the fonts checked against `data/fonts/SHA256SUMS`),
   then `qrec --version`.
4. `doctor`: `qrec doctor`, text and JSON (`doctor.json`), as on a
   machine without a desktop session. It must exit 0 with screens and
   audio off, no required check failed and every check of what records
   and exports on the CPU passed (`DOCTOR_OK`). pactl must fail with "can't
   reach the sound server": that shows it is installed, runs and is new
   enough. No sound server is started: on a desktop it is the session's
   (PipeWire's pipewire-pulse, or PulseAudio), which the lists leave to
   the desktop, and one started as root in a container would test the
   container. GStreamer must scan the distribution's plugin folder through
   the copy Qrec makes without the GPU probers it holds (A§8.10), and no
   GStreamer registry may name a prober.
5. `tests`: the headless tests of the CLI and its data: qrec-cli's
   `parse` and `exec`, qrec's `cli` and `preview`, qrec-shell's
   `plans_ffmpeg` and qrec-gui's `package_data` (`cargo test --release`,
   so they reuse the build). Every process they start shares one plugin
   folder, links to the distribution's plugins but the probers
   (`gst_plugins::DENIED`, read from the source), and one registry, made
   before they start.
6. `hints`: `cli.rs`'s `the_doctors_hints_name_packages_this_distribution_has`,
   which only this runs (it is ignored elsewhere): every package the
   doctor's hints name for this distribution exists there (`apt-cache
   policy` has a candidate, `pacman -Si` knows it) and ships the plugin,
   library or program it is named for, itself or through a package it
   depends on (`dpkg-query -L` and `-W`, `pacman -Qlq` and `-Qi`).

Then a fresh container of the same image installs the run list alone,
gets the built binary and `data/install.sh`'s files, and runs
`run-list-deps`, `run-list-install`, `run-list-ldd` (ldd finds every
library the binary links) and `run-list-doctor` (the doctor as in step 4,
`run-list-doctor.json`; jq is installed after it ran). The .deb's test
(`packaging/deb/test.sh`) runs that step too, on what apt installed with
the package, and `registries` (no registry names a prober) as its last:
a change to `DOCTOR_OK` or the doctor's checks holds the .deb to it as
well.

Containers run at `nice 19` on at most `JOBS` CPUs (default 3) with 12 GB,
one at a time, and get no device, display, session bus or sound server:
nothing there can open a GPU. Everything goes under `tmp/distros/`
(`QREC_DISTROS_DIR`), owned by you: `<image>/out/` (`summary.txt` first,
then each step's log and the doctors' JSON), `<image>/target/` (emptied
at the end unless `QREC_DISTROS_KEEP=1`) and `cargo-home/`, cargo's
downloads, which the images share. A failed step fails the run and prints
the end of its log. `docker stop` ends a container's step at once (TERM,
and KILL 30 s later) and gives you its files, and Ctrl-C does that and
stops the run; the next run of that image first removes a container a
stopped run left. On 3 CPUs an image takes 9 to 15 minutes (December
2026: Arch 9, Debian testing 12, Ubuntu 26.04 14½): 1 to 3 for the
packages, 3 to 4 for the build, 5 to 6 for the tests and 1 for the run
list alone.

## In CI

`.github/workflows/distros.yml` runs `check.sh` for each image in a job of
its own (`JOBS=4`, `fail-fast: false`): every Monday, on demand, and on
pushes and pull requests that change what it checks (the lists and this
folder, `data/`, the Cargo manifests and lock, the GUI's build script,
the doctor's hints, its checks and the probers' list, and `plans_ffmpeg`
with the export and frame planners it runs through each distribution's
ffmpeg). `cli.rs`, where the hints test lives, isn't among them: it
changes with most CLI work, and Monday's run covers it. Nor is a fix
elsewhere for what a run found: after one, run the workflow on its branch
by hand (`gh workflow run distros.yml --ref <branch>`, or Run workflow
under Actions, Distributions), since the Monday run checks main alone.
Arch and Debian testing change every day, so a red Monday with no change
of ours is news from the distribution: read the failed step's log in the
job's artifact (`qrec-distros-<image>`). No release waits for it. It
caches cargo's downloads only (`registry/index` and `registry/cache`,
about 40 MB), saved by the Ubuntu job when `Cargo.lock` changes: the
repository's 10 GB of caches also hold the AppImage's builder image
(3 GB) and its cargo cache, and a fresh build against today's packages is
the point.
