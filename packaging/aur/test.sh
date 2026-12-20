#!/bin/sh
# Builds Qrec's AUR packages with makepkg in docker containers of today's
# archlinux:latest, as an AUR user's machine builds them, and tries them
# there (packaging/aur/README.md, "Try it"):
#
#   packaging/aur/test.sh [PACKAGE...]
#   packaging/aur/test.sh --from DIR PACKAGE
#
# PACKAGE is one of KNOWN_PACKAGES (below), all of them by default, run one
# after another. Each is this checkout's packaging/aur/<package>/PKGBUILD,
# rendered as the AUR's copy is:
#
#   qrec      packaging/source-tarball.sh makes the vendored source tarball
#             of HEAD (or, when tracked files changed, of those files as
#             they are: git stash create) with the dev shell's cargo, GNU
#             tar and xz, and its sha256 takes the place of the PKGBUILD's
#             one SKIP. The tarball goes next to the PKGBUILD under the name
#             its source gives it, where makepkg finds it: nothing comes
#             from GitHub, and a version that isn't released yet builds.
#   qrec-git  the PKGBUILD as it is, and next to it qrec.git, a bare
#             repository of HEAD (or of git stash create's commit, as for
#             qrec) as its main, with every tag: makepkg's git takes the
#             PKGBUILD's git source from there (url.insteadOf, in the
#             config MAKEPKG_GIT_CONFIG gives it), so nothing comes from
#             GitHub and the commit needn't be pushed. makepkg must build
#             that commit, and its pkgver() give git describe's version of
#             it.
#
# With --from, DIR holds a PKGBUILD as the AUR will have it, and for qrec
# the tarball under the name its source gives it: test.sh tries those files
# as they are, and for qrec-git adds qrec.git as above. publish.sh tests
# what it would push this way, and pushes the .SRCINFO this writes.
#
# A container of archlinux:latest then builds it as an AUR user does, and
# checks it:
#
#   deps        pacman -Syu with base-devel and namcap;
#   builder     an unprivileged user (makepkg refuses root), who may run
#               pacman through sudo, gets the PKGBUILD and its sources;
#   srcinfo     makepkg --printsrcinfo: the .SRCINFO the AUR shows;
#   namcap-pkgbuild
#               namcap on the PKGBUILD: no error or warning;
#   makepkg     makepkg --syncdeps: the dependencies from Arch's
#               repositories, then build(), check() and package(), with
#               every source found next to the PKGBUILD, none downloaded
#               (qrec-git's prepare() fetches the crates from crates.io);
#   namcap-package
#               namcap on the package, with what it depends on installed:
#               no error, and no warning but NAMCAP_EXPECTED's (below).
#
# Then a fresh container of the same image installs the package with
# pacman -U, as people do, and tries it:
#
#   install     pacman -U, which brings what the package depends on;
#   version     pacman has the package's version, and qrec --version says
#               the version of the Cargo.toml it was built from;
#   files       /usr/bin/qrec and every file data/install.sh installs (the
#               desktop entry, the metainfo, the icons, the GUI's three
#               fonts, and the five license texts in
#               /usr/share/licenses/<package>) are the package's, and those
#               install.sh makes of the tree makepkg built (this checkout's,
#               or with --from the PKGBUILD's source) byte for byte, the
#               fonts' sums its data/fonts/SHA256SUMS's, and the package
#               has no other file;
#   ldd         ldd finds every library /usr/bin/qrec links;
#   doctor      packaging/distros/check.sh's doctor of the run list alone,
#               here of what pacman installed, before any test tool: qrec
#               doctor, text and JSON (run-list-doctor.json), must exit 0
#               with screens and audio off (no display, no sound server),
#               no required check failed and check.sh's DOCTOR_OK passed,
#               pactl failing only to reach the sound server, GStreamer
#               scanning Arch's plugin folder through Qrec's copy without
#               the GPU probers it holds, and no registry naming one;
#   tools       the test's own: jq, Xvfb, D-Bus and procps;
#   init, scene, take, export, window, fonts
#               packaging/deb/test.sh's steps of these names: on the fake
#               capture backend, a project, a scene (a screen, a camera, a
#               mic), a 6 s take and its MP4 export, which ffprobe must read
#               as H.264 and AAC; the window on a private Xvfb, still
#               running after 30 s, with a screenshot, and its log saying
#               the three bundled fonts resolve (from /usr/share/qrec/fonts);
#   registry    after the take, the export and the window, still no
#               registry names a GPU prober (check.sh's registries step).
#
# Results go to $QREC_AUR_DIR/<package>/out/ (QREC_AUR_DIR: <repo>/tmp/aur):
# summary.txt first, then a log per step, the .SRCINFO, namcap's reports,
# the package and the screenshot; the rendered PKGBUILD and its sources to
# <package>/in/, the tarballs to source/, and pacman's downloads, which
# the containers share, to pacman-cache/. The checks hold the package to
# this checkout (check.sh's DOCTOR_OK, gst_plugins.rs's DENIED, the steps'
# commands), and its files to its own source. Containers run at nice 19
# on at most $JOBS CPUs (default 3; cargo's jobs and the tests' threads
# too) and 12 GB, see this checkout read-only and get no device, display,
# session bus or sound server. A failed step fails the run, and the end of
# its log is printed. docker stop ends a container's step at once (stop,
# below), and Ctrl-C the run as well.
set -eu

# The packages this script builds, each packaging/aur/<package>/PKGBUILD
# with a stage_<package> (dashes as underscores) below.
KNOWN_PACKAGES="qrec qrec-git"
DEFAULT_PACKAGES="qrec qrec-git"
IMAGE=archlinux:latest

# The warnings namcap may give a package, one a line as namcap -m writes
# them after "W: ", and why:
#   unused-sodepend /usr/lib64/ld-linux-x86-64.so.2 usr/bin/qrec
#       namcap's check, ldd -r -u, counts the dynamic loader as unused,
#       though the binary takes __tls_get_addr from it.
# And "dependency-not-needed" for a package of the Arch run list
# (packaging/distros/arch-run.txt): Qrec loads its GStreamer plugins and
# runs its programs, so no file of the package links them.
NAMCAP_EXPECTED="unused-sodepend /usr/lib64/ld-linux-x86-64.so.2 usr/bin/qrec"

# --- In the containers ---------------------------------------------------------

SRC=/src
OUT=/out
SELF=$SRC/packaging/aur/test.sh
CHECK=$SRC/packaging/distros/check.sh
DEB_TEST=$SRC/packaging/deb/test.sh
BUILD=/home/builder/build
# The package a container builds or tries (docker run -e PACKAGE=...).
PACKAGE=${PACKAGE:-}

say() { printf '%s\n' "$*" >> "$OUT/summary.txt"; }

# 75 -> 1m15s
duration() { printf '%dm%02ds' $(($1 / 60)) $(($1 % 60)); }

# step NAME SECONDS: runs step_NAME (dashes as underscores) in a shell of
# its own (timeout can't run a function) with a deadline, its output to
# $OUT/NAME.txt and "ok" or "FAIL" to summary.txt. Returns its status. It
# runs in the background while this shell waits for it: a shell runs a
# trap only once the command in the foreground has ended, but a signal
# ends a wait at once, so stop (below) can end the step.
step() {
	step_name=$1
	step_began=$(date +%s)
	step_status=0
	timeout -k 30 "$2" sh "$SELF" --step "$1" > "$OUT/$1.txt" 2>&1 &
	step_pid=$!
	wait "$step_pid" || step_status=$?
	step_pid=
	took=$(duration $(($(date +%s) - step_began)))
	case $step_status in
		0) say "ok    $1 ($took)" ;;
		124) say "FAIL  $1 (timed out after $took), see $1.txt" ;;
		137) say "FAIL  $1 (killed after $took: its deadline, or memory), see $1.txt" ;;
		*) say "FAIL  $1 (exit $step_status after $took), see $1.txt" ;;
	esac
	return "$step_status"
}

# The containers' trap for HUP, INT and TERM (Ctrl-C, docker stop), which
# docker's init passes to this shell alone: timeout passes TERM on to the
# step's processes, which have 30 s to end before it kills them, and the
# EXIT trap then gives the files back.
stop() {
	trap '' HUP INT TERM
	if [ -n "${step_pid:-}" ]; then
		kill -TERM "$step_pid" 2> /dev/null || :
		wait "$step_pid" 2> /dev/null || :
		say "FAIL  $step_name (stopped after $(duration $(($(date +%s) - step_began)))), see $step_name.txt"
	fi
	exit 1
}

# A list of packaging/distros, one name per line ('#' starts a comment).
list() { sed -e 's/#.*//' "$SRC/packaging/distros/$1" | tr -s ' \t' '\n' | sed '/^$/d'; }

# as_builder COMMAND...: COMMAND in the build folder, as the builder.
as_builder() {
	(cd "$BUILD" && runuser -u builder -- env HOME=/home/builder USER=builder LOGNAME=builder "$@")
}

# namcap_problems REPORT: the lines of namcap -m's REPORT a package must
# not have: errors, and warnings but those NAMCAP_EXPECTED explains.
namcap_problems() {
	run=" $(list arch-run.txt | tr '\n' ' ')"
	expected="
$NAMCAP_EXPECTED
"
	while IFS= read -r line; do
		case $line in
			*' E: '*) printf '%s\n' "$line" ;;
			*' W: '*)
				warning=${line#*' W: '}
				case $expected in
					*"
$warning
"*) continue ;;
				esac
				tag=${warning%% *}
				if [ "$tag" = dependency-not-needed ]; then
					case $run in
						*" ${line##* } "*) continue ;;
					esac
				fi
				printf '%s\n' "$line"
				;;
		esac
	done < "$1"
}

# The built package's path in $OUT (step_makepkg names it, once its checks
# have passed).
package_file() {
	[ -s "$OUT/package" ] || { echo "no package: the build didn't make one" >&2; return 1; }
	printf '%s\n' "$OUT/$(cat "$OUT/package")"
}

step_deps() {
	# The keyring first, for an image older than a packager's key.
	pacman -Sy --noconfirm --needed archlinux-keyring
	pacman -Su --noconfirm --needed base-devel namcap
}

# The builder: the host's user id when it is free, so that what it writes
# in $OUT is the caller's.
step_builder() {
	if [ "$HOST_UID" != 0 ] && ! getent passwd "$HOST_UID" > /dev/null; then
		useradd -m -u "$HOST_UID" builder
	else
		useradd -m builder
	fi
	# makepkg --syncdeps installs the dependencies with sudo pacman.
	echo 'builder ALL=(root) NOPASSWD: /usr/bin/pacman' > /etc/sudoers.d/builder
	chmod 440 /etc/sudoers.d/builder
	mkdir -p "$BUILD"
	cp -a /in/. "$BUILD/"
	chown -R builder: /home/builder
	ls -l "$BUILD"
}

step_srcinfo() {
	as_builder makepkg --printsrcinfo > "$OUT/.SRCINFO"
	cat "$OUT/.SRCINFO"
}

step_namcap_pkgbuild() {
	status=0
	namcap -m "$BUILD/PKGBUILD" > "$OUT/namcap-PKGBUILD.txt" 2>&1 || status=$?
	cat "$OUT/namcap-PKGBUILD.txt"
	[ "$status" = 0 ] || { echo "namcap exited $status"; return 1; }
	problems=$(grep -E ' [EW]: ' "$OUT/namcap-PKGBUILD.txt" || :)
	if [ -n "$problems" ]; then
		printf 'namcap finds these in the PKGBUILD:\n%s\n' "$problems"
		return 1
	fi
	echo "namcap finds nothing wrong in the PKGBUILD."
}

# The PKGBUILD's git sources (its .SRCINFO's) as makepkg's git clone gets
# them: without NAME::, git+, #fragment and ?query.
git_sources() {
	sed -n 's/^\tsource = \(.*::\)\{0,1\}git+//p' "$OUT/.SRCINFO" | sed 's/[#?].*//'
}

# describe_version DESCRIBE: the pkgver qrec-git's pkgver() makes of git
# describe's DESCRIBE (package_data checks its text): v0.2.1-19-g46f182a
# gives 0.2.1.r19.g46f182a.
describe_version() { printf '%s\n' "$1" | sed 's/^v//;s/\([^-]*-g\)/r\1/;s/-/./g'; }

step_makepkg() {
	set -- makepkg --syncdeps --noconfirm --nocolor --noprogressbar
	# The git source comes from qrec.git, the export of the checkout that
	# the host put next to the PKGBUILD: makepkg's git takes the source's
	# URL from there. makepkg gives its git no ~/.gitconfig
	# (GIT_CONFIG_GLOBAL=/dev/null) and MAKEPKG_GIT_CONFIG, or
	# /etc/makepkg.d/gitconfig, as the system's.
	if [ -d "$BUILD/qrec.git" ]; then
		urls=$(git_sources)
		[ -n "$urls" ] || { echo "qrec.git is there for a git source, and the PKGBUILD has none"; return 1; }
		gitconfig=/home/builder/makepkg-gitconfig
		for url in $urls; do
			printf '[url "file://%s/qrec.git"]\n\tinsteadOf = %s\n' "$BUILD" "$url"
		done > "$gitconfig"
		chown builder: "$gitconfig"
		echo "makepkg's git takes the PKGBUILD's git source from qrec.git (MAKEPKG_GIT_CONFIG=$gitconfig):"
		cat "$gitconfig"
		set -- env MAKEPKG_GIT_CONFIG="$gitconfig" "$@"
	fi
	as_builder "$@"
	# makepkg says "-> Downloading NAME..." for a source it fetches, and
	# "-> Found NAME" for one that is there already. This step's output is
	# $OUT/makepkg.txt (grep -q: GNU grep won't print into the file it
	# reads).
	if grep -q -F -e '-> Downloading' "$OUT/makepkg.txt"; then
		echo "makepkg downloaded a source (above): each must be next to the PKGBUILD"
		return 1
	fi
	as_builder makepkg --packagelist > /tmp/packagelist
	file=
	while read -r listed; do
		[ -f "$listed" ] || continue
		cp "$listed" "$OUT/"
		if [ "$(pacman -Qp "$listed" | cut -d' ' -f1)" = "$PACKAGE" ]; then
			file=$listed
		fi
	done < /tmp/packagelist
	[ -n "$file" ] || { echo "makepkg made no $PACKAGE package: $(cat /tmp/packagelist)"; return 1; }
	# The source tree makepkg built: the one folder in src/ with a
	# Cargo.toml.
	set -- "$BUILD"/src/*/Cargo.toml
	{ [ $# = 1 ] && [ -f "$1" ]; } || { echo "makepkg's src/ holds no one source tree: $*"; return 1; }
	tree=${1%/Cargo.toml}
	# The version of the Cargo.toml it was built from, which qrec --version
	# says.
	sed -n '/^\[workspace\.package\]/,/^\[/s/^version *= *"\([^"]*\)".*/\1/p' "$tree/Cargo.toml" > "$OUT/version"
	[ -s "$OUT/version" ] || { echo "no [workspace.package] version in $tree/Cargo.toml"; return 1; }
	if [ -d "$BUILD/qrec.git" ]; then
		# It built the commit qrec.git holds, and pkgver() gave its git
		# describe.
		want=$(as_builder git -C "$BUILD/qrec.git" rev-parse HEAD)
		got=$(as_builder git -C "$tree" rev-parse HEAD)
		[ "$got" = "$want" ] || { echo "makepkg built commit $got, not qrec.git's $want"; return 1; }
		describe=$(as_builder git -C "$BUILD/qrec.git" describe --long --abbrev=7 HEAD)
		made=$(pacman -Qp "$file" | cut -d' ' -f2)
		if [ "${made%-*}" != "$(describe_version "$describe")" ]; then
			echo "pkgver() made ${made%-*}, not $(describe_version "$describe") (git describe: $describe)"
			return 1
		fi
		say "info  the git source: commit $want, $describe: pkgver ${made%-*}"
	fi
	# What the try container holds the installed files to: the files
	# data/install.sh makes of this tree, as package() runs it, with their
	# sha256s, and the fonts' sums.
	rm -rf /tmp/expected
	sh "$tree/data/install.sh" /tmp/expected/usr "$PACKAGE"
	(cd /tmp/expected && find . ! -type d -exec sha256sum {} +) | sed 's|  \./|  /|' | LC_ALL=C sort -k 2 \
		> "$OUT/expected-files.txt"
	cp "$tree/data/fonts/SHA256SUMS" "$OUT/fonts.sha256"
	# Last, once every check above has passed: the package's name, which
	# the try container installs (package_file).
	basename "$file" > "$OUT/package"
	say "info  ${file##*/}, $(du -h "$file" | cut -f1); Qrec $(cat "$OUT/version")"
	say "info  $(rustc --version), $(pacman -Q gtk4 libadwaita gstreamer gst-editing-services ffmpeg | tr '\n' ' ')"
}

step_namcap_package() {
	file=$(package_file)
	status=0
	namcap -m -i "$file" > "$OUT/namcap-package.txt" 2>&1 || status=$?
	cat "$OUT/namcap-package.txt"
	[ "$status" = 0 ] || { echo "namcap exited $status"; return 1; }
	problems=$(namcap_problems "$OUT/namcap-package.txt")
	# Its warnings by tag, for the summary: "dependency-not-needed (10), ...".
	warnings=$(grep ' W: ' "$OUT/namcap-package.txt" | sed 's/^.* W: \([^ ]*\).*/\1/' | sort | uniq -c \
		| awk '{ printf "%s%s (%d)", sep, $2, $1; sep = ", " }')
	say "info  namcap's warnings: ${warnings:-none}"
	if [ -n "$problems" ]; then
		printf 'namcap finds these in the package, which NAMCAP_EXPECTED doesn'\''t explain:\n%s\n' "$problems"
		return 1
	fi
	echo "namcap finds nothing wrong in the package but what NAMCAP_EXPECTED explains."
}

step_install() {
	file=$(package_file)
	pacman -Sy --noconfirm --needed archlinux-keyring
	pacman -Su --noconfirm
	before=$(pacman -Qq | wc -l)
	began=$(date +%s)
	pacman -U --noconfirm "$file"
	after=$(pacman -Qq | wc -l)
	pacman -Q > "$OUT/packages.txt"
	say "info  pacman installed $((after - before)) packages in $(duration $(($(date +%s) - began)))"
}

step_version() {
	file=$(package_file)
	installed=$(pacman -Q "$PACKAGE")
	built=$(pacman -Qp "$file")
	echo "installed: $installed; the package: $built"
	[ "$installed" = "$built" ] || { echo "pacman has $installed, not the package's $built"; return 1; }
	qrec=$(command -v qrec) || { echo "no qrec on PATH"; return 1; }
	# Arch's /usr/sbin is a link to bin, and comes first in docker's PATH.
	[ "$(readlink -f "$qrec")" = /usr/bin/qrec ] || { echo "qrec on PATH is $qrec, not /usr/bin/qrec"; return 1; }
	said=$(qrec --version)
	echo "qrec --version: $said"
	[ "$said" = "qrec $(cat "$OUT/version")" ] || { echo "it says '$said', not 'qrec $(cat "$OUT/version")'"; return 1; }
	say "info  $said, the package $installed"
}

step_files() {
	# The build wrote what data/install.sh makes of the source tree, with
	# each file's sha256 (step_makepkg).
	[ -s "$OUT/expected-files.txt" ] || { echo "no expected-files.txt: the build writes it"; return 1; }
	{
		echo /usr/bin/qrec
		sed 's/^[0-9a-f]*  //' "$OUT/expected-files.txt"
	} | sort > /tmp/expected.txt
	pacman -Qlq "$PACKAGE" | sed '/\/$/d' | sort > /tmp/owned.txt
	problems=
	[ -x /usr/bin/qrec ] || problems="$problems
/usr/bin/qrec isn't an executable"
	grep -qxF /usr/bin/qrec /tmp/owned.txt || problems="$problems
/usr/bin/qrec isn't the package's"
	while read -r sum file; do
		if ! grep -qxF "$file" /tmp/owned.txt; then
			problems="$problems
$file isn't the package's"
		elif [ ! -f "$file" ]; then
			problems="$problems
$file is missing"
		elif [ "$(sha256sum < "$file" | cut -d' ' -f1)" != "$sum" ]; then
			problems="$problems
$file isn't what data/install.sh makes of the source"
		fi
	done < "$OUT/expected-files.txt"
	while read -r file; do
		grep -qxF "$file" /tmp/expected.txt || problems="$problems
the package has $file, which neither data/install.sh nor the binary is"
	done < /tmp/owned.txt
	if ! (cd /usr/share/qrec/fonts && sha256sum -c "$OUT/fonts.sha256"); then
		problems="$problems
the fonts in /usr/share/qrec/fonts aren't the source's data/fonts/SHA256SUMS's"
	fi
	if [ -n "$problems" ]; then
		printf 'The installed files are wrong:%s\n' "$problems"
		return 1
	fi
	echo "/usr/bin/qrec and the $(wc -l < "$OUT/expected-files.txt") files data/install.sh makes of the source, and no other:"
	sed 's/^/  /' /tmp/expected.txt
}

step_ldd() {
	ldd /usr/bin/qrec > /tmp/ldd.txt
	cat /tmp/ldd.txt
	if grep -q 'not found' /tmp/ldd.txt; then
		echo "Its dependencies leave out:"
		grep 'not found' /tmp/ldd.txt
		return 1
	fi
	echo "ldd finds each of the $(grep -c '=>' /tmp/ldd.txt) libraries."
}

step_doctor() {
	status=0
	sh "$CHECK" --step run-list-doctor || status=$?
	# What a container can't give it, for the summary.
	jq -r '(.data // .error.details).checks[]? | select(.ok | not) | "info  doctor: \(.id): \(.detail)"' \
		"$OUT/run-list-doctor.json" >> "$OUT/summary.txt" 2> /dev/null || :
	return "$status"
}

step_tools() {
	pacman -S --noconfirm --needed jq xorg-server-xvfb dbus procps-ng
}

step_init() { sh "$DEB_TEST" --step init; }
step_scene() { sh "$DEB_TEST" --step scene; }
step_take() { sh "$DEB_TEST" --step take; }
step_export() { sh "$DEB_TEST" --step export; }
step_window() { sh "$DEB_TEST" --step window; }
step_fonts() { sh "$DEB_TEST" --step fonts; }
step_registry() { sh "$CHECK" --step registries; }

# The first container: makepkg, and namcap on what it made.
build() {
	trap stop HUP INT TERM
	trap 'chown -R "$HOST_UID:$HOST_GID" "$OUT" /var/cache/pacman/pkg 2> /dev/null || :' EXIT
	unset DISPLAY WAYLAND_DISPLAY WAYLAND_SOCKET DBUS_SESSION_BUS_ADDRESS
	export HOME=/root CARGO_BUILD_JOBS="$JOBS" RUST_TEST_THREADS="$JOBS" CARGO_TERM_COLOR=never
	find "$OUT" -mindepth 1 -delete
	began=$(date +%s)
	# shellcheck source=/dev/null
	. /etc/os-release
	say "host  $PRETTY_NAME, kernel $(uname -r), $JOBS CPUs: makepkg $PACKAGE"
	if step deps 1800 && step builder 120 && step srcinfo 120; then
		step namcap-pkgbuild 300 || :
		if step makepkg 7200; then
			step namcap-package 600 || :
		fi
	fi
	say "done  the build in $(duration $(($(date +%s) - began)))"
}

# The second container: the package installed and tried.
try() {
	trap stop HUP INT TERM
	trap 'chown -R "$HOST_UID:$HOST_GID" "$OUT" /var/cache/pacman/pkg 2> /dev/null || :' EXIT
	unset DISPLAY WAYLAND_DISPLAY WAYLAND_SOCKET DBUS_SESSION_BUS_ADDRESS PULSE_SERVER QREC_CAPTURE_BACKEND
	export HOME=/root XDG_RUNTIME_DIR=/tmp/runtime
	mkdir -p "$XDG_RUNTIME_DIR" && chmod 700 "$XDG_RUNTIME_DIR"
	began=$(date +%s)
	say "host  a fresh container: pacman -U $(cat "$OUT/package")"
	if step install 1800; then
		step version 60 || :
		step files 120 || :
		step ldd 60 || :
		step doctor 900 || :
		if step tools 900; then
			# From here on, the fake capture backend: a container has no
			# screen, camera or mic.
			export QREC_CAPTURE_BACKEND=fake
			if step init 120; then
				if step scene 120 && step take 300; then
					step export 600 || :
				fi
				step window 300 || :
				step fonts 30 || :
			fi
			step registry 60 || :
		fi
	fi
	say "done  the try in $(duration $(($(date +%s) - began)))"
}

# --- On the host -----------------------------------------------------------------

die() { printf 'test.sh: %s\n' "$*" >&2; exit 2; }

# names DIR: the names in DIR, on one line.
names() { find "$1" -mindepth 1 -maxdepth 1 -printf '%f\n' | LC_ALL=C sort | paste -s -d ' ' -; }

# checkout_rev: the commit of this checkout that a package is built from,
# HEAD's, or when tracked files changed since, git stash create's of them as
# they are (untracked files are in neither until git add has them).
checkout_rev() {
	top=$(git -C "$repo" rev-parse --show-toplevel 2> /dev/null) || top=
	if [ -z "$top" ] || [ "$(cd "$top" && pwd -P)" != "$(cd "$repo" && pwd -P)" ]; then
		die "$repo isn't a git checkout, whose source the packages would be built from"
	fi
	if [ -z "$(git -C "$repo" status --porcelain --untracked-files=no)" ]; then
		git -C "$repo" rev-parse HEAD
		return
	fi
	rev=$(git -C "$repo" stash create) || rev=
	[ -n "$rev" ] || die "git stash create failed"
	echo "   Tracked files changed since HEAD: the source holds them as they are (commit $rev)." >&2
	printf '%s\n' "$rev"
}

# stage_qrec IN: qrec's PKGBUILD, rendered with the sha256 of this
# checkout's vendored source tarball, and the tarball under the PKGBUILD's
# name for it, in IN; or with --from, its folder's files as they are.
stage_qrec() {
	if [ -n "$from" ]; then
		cp -a "$from/." "$1/"
		echo "   $(names "$1")"
		return
	fi
	pkgbuild=$here/qrec/PKGBUILD
	pkgver=$(sed -n 's/^pkgver=//p' "$pkgbuild")
	pkgrel=$(sed -n 's/^pkgrel=//p' "$pkgbuild")
	version=$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version *= *"\([^"]*\)".*/\1/p' "$repo/Cargo.toml")
	[ "$pkgver" = "$version" ] \
		|| die "packaging/aur/qrec/PKGBUILD says pkgver=$pkgver, Cargo.toml $version: a release commit sets both"
	skips=$(grep -o "'SKIP'" "$pkgbuild" | wc -l)
	[ "$skips" -eq 1 ] \
		|| die "packaging/aur/qrec/PKGBUILD has $skips 'SKIP's, not the one sum the tarball's sha256 replaces"
	rev=$(checkout_rev) || exit 2
	tarball=$(sh "$repo/packaging/source-tarball.sh" "$rev" "$work/source") \
		|| die "packaging/source-tarball.sh failed"
	[ "${tarball##*/}" = "qrec-$pkgver-vendored.tar.xz" ] || die "source-tarball.sh made $tarball, not Qrec $pkgver's"
	sum=$(sha256sum < "$tarball" | cut -d' ' -f1)
	sed "s/'SKIP'/'$sum'/" "$pkgbuild" > "$1/PKGBUILD"
	cp "$tarball" "$1/qrec-$pkgver-$pkgrel-vendored.tar.xz"
	echo "   PKGBUILD with sha256 $sum, and qrec-$pkgver-$pkgrel-vendored.tar.xz"
}

# stage_qrec_git IN: qrec-git's PKGBUILD as it is, or with --from its
# folder's files, and next to it qrec.git, a bare repository of this
# checkout's commit as its main, with every tag (pkgver() reads them), where
# the build container's git takes the PKGBUILD's git source from.
stage_qrec_git() {
	if [ -n "$from" ]; then
		cp -a "$from/." "$1/"
	else
		cp "$here/qrec-git/PKGBUILD" "$1/PKGBUILD"
	fi
	rev=$(checkout_rev) || exit 2
	git -c init.defaultBranch=main init -q --bare "$1/qrec.git"
	# --no-verify: no hook of this repository's runs for it.
	git -C "$repo" push -q --no-verify "$1/qrec.git" "$rev:refs/heads/main" 'refs/tags/*:refs/tags/*' \
		|| die "git push into $1/qrec.git failed"
	describe=$(git -C "$1/qrec.git" describe --long --abbrev=7 main 2> /dev/null) \
		|| die "git describe finds no release tag before $rev, and qrec-git's pkgver() needs one: git fetch --tags"
	echo "   $(names "$1"): commit $rev ($describe) as main, with $(git -C "$1/qrec.git" tag | wc -l) tags"
}

host() {
	command -v docker > /dev/null || die "needs docker"
	# Ctrl-C reaches docker too, which passes it to the container and returns
	# once that has stopped: then stop, rather than go on to the next package
	# (the shell runs this when docker returns).
	trap 'echo "test.sh: stopped" >&2; exit 1' HUP INT TERM
	here=$(cd "$(dirname "$0")" && pwd)
	repo=$(cd "$here/../.." && pwd)
	work=${QREC_AUR_DIR:-$repo/tmp/aur}
	cpus=${JOBS:-3}
	from=
	if [ "${1:-}" = --from ]; then
		[ $# = 3 ] || die "usage: packaging/aur/test.sh --from DIR PACKAGE"
		[ -f "$2/PKGBUILD" ] || die "$2 has no PKGBUILD"
		from=$(cd "$2" && pwd)
		shift 2
	fi
	# shellcheck disable=SC2086
	[ $# -gt 0 ] || set -- $DEFAULT_PACKAGES
	for package do
		case " $KNOWN_PACKAGES " in
			*" $package "*) ;;
			*) die "no package $package: test.sh builds $KNOWN_PACKAGES" ;;
		esac
	done
	mkdir -p "$work/source" "$work/pacman-cache"
	work=$(cd "$work" && pwd)
	failed=
	for package do
		dir=$work/$package
		# Made here, so they are yours; the containers write into out/, delete
		# what a run before wrote and give you what they write.
		rm -rf "$dir/in"
		mkdir -p "$dir/in" "$dir/out"
		began=$(date +%s)
		if [ -n "$from" ]; then
			echo "== $package: the files in $from, as they are"
		else
			echo "== $package: the PKGBUILD as the AUR has it, with this checkout's source"
		fi
		"stage_$(printf '%s' "$package" | tr - _)" "$dir/in"
		# A run of this package that was stopped may still be ending: it would
		# take the names and write where these will.
		docker rm -f "qrec-aur-build-$package" "qrec-aur-try-$package" > /dev/null 2>&1 || :
		echo "== $package: makepkg in $IMAGE ($cpus CPUs)"
		# The first container empties out/ as it starts, so its exit status
		# says whether what out/ holds is this run's.
		first=0
		# nice inside the container: the CLI's nice wouldn't reach it.
		docker run --rm --init --name "qrec-aur-build-$package" --cpus="$cpus" --cpu-shares=256 --memory=12g \
			-v "$repo:/src:ro" -v "$dir/in:/in:ro" -v "$dir/out:/out" \
			-v "$work/pacman-cache:/var/cache/pacman/pkg" \
			-e JOBS="$cpus" -e PACKAGE="$package" -e HOST_UID="$(id -u)" -e HOST_GID="$(id -g)" \
			"$IMAGE" nice -n 19 sh /src/packaging/aur/test.sh --build || first=$?
		second=skipped
		if [ "$first" = 0 ] && [ -s "$dir/out/package" ]; then
			echo "== $package: pacman -U in a fresh $IMAGE"
			second=0
			docker run --rm --init --name "qrec-aur-try-$package" --cpus="$cpus" --cpu-shares=256 --memory=12g \
				-v "$repo:/src:ro" -v "$dir/out:/out" -v "$work/pacman-cache:/var/cache/pacman/pkg" \
				-e JOBS="$cpus" -e PACKAGE="$package" -e HOST_UID="$(id -u)" -e HOST_GID="$(id -g)" \
				"$IMAGE" nice -n 19 sh /src/packaging/aur/test.sh --try || second=$?
		fi
		summary=$dir/out/summary.txt
		took=$(duration $(($(date +%s) - began)))
		if [ "$first" = 0 ] && [ -s "$summary" ]; then
			cat "$summary"
			# The end of each failed step's log, so CI's log shows it.
			sed -n 's/^FAIL  \([a-z-]*\) .*/\1/p' "$summary" | while read -r failure; do
				echo "-- the end of $failure.txt"
				tail -n 40 "$dir/out/$failure.txt" || :
			done
		fi
		# Both containers ran to their end, and no step failed.
		if [ "$first" = 0 ] && [ "$second" = 0 ] && [ "$(grep -c '^done ' "$summary" 2> /dev/null)" = 2 ] \
			&& ! grep -q '^FAIL' "$summary"; then
			echo "== $package: passed in $took"
		else
			echo "== $package: FAILED in $took (the containers exited $first and $second; results in $dir/out)"
			failed="$failed $package"
		fi
	done
	[ -z "$failed" ] || { echo "test.sh: failed:$failed" >&2; exit 1; }
}

case ${1:-} in
	--build) build ;;
	--try) try ;;
	--step) "step_$(printf '%s' "$2" | tr - _)" ;;
	*) host "$@" ;;
esac
