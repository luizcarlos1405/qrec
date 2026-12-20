#!/bin/sh
# Installs Qrec's .deb with apt in fresh docker containers and tries it
# there (packaging/deb/README.md, "Try it").
#
#   packaging/deb/test.sh [DEB] [IMAGE[:norec]...]
#
# DEB defaults to the .deb in $QREC_DEB_DIR/out (QREC_DEB_DIR: <repo>/tmp/deb),
# the one packaging/deb/build.sh made last (the newest, if there are more).
# The runs default to ubuntu:26.04, ubuntu:26.04:norec, debian:testing and
# ubuntu:rolling, one after another; IMAGE:norec installs the .deb without
# its Recommends. CI runs the first two before a release may attach the
# .deb, and the other two in a job no release waits for
# (.github/workflows/packages.yml).
#
# Each container sees the .deb and this checkout read-only and gets no
# device, display, session bus or sound server. It installs the .deb with
# apt, as people do, and runs these steps:
#
#   install     apt-get install of the .deb, with --install-recommends
#               (--no-install-recommends for :norec): how many packages
#               came with it, and how long it took;
#   recommends  which of its Recommends are installed: with Recommends,
#               every one (apt skips one it can't install);
#   version     the package installed is the .deb's, and qrec --version
#               says its version (without +git... and -1);
#   files       /usr/bin/qrec and every file data/install.sh installs (the
#               desktop entry, the metainfo, the icons and the GUI's three
#               fonts) are the package's, and this checkout's byte for byte,
#               the fonts' sums data/fonts/SHA256SUMS's; the license texts
#               are in /usr/share/doc/qrec/copyright, not share/licenses;
#   ldd         ldd finds every library /usr/bin/qrec links;
#   doctor      packaging/distros/check.sh's doctor of the run list alone,
#               here of what apt installed, before jq (which it installs
#               then) or any other test tool: qrec doctor, text and JSON
#               (run-list-doctor.json), must exit 0 with screens and audio
#               off (no display, no sound server), no required check
#               failed and check.sh's DOCTOR_OK passed, pactl failing only
#               to reach the sound server, GStreamer scanning the
#               distribution's plugin folder through Qrec's copy without the
#               GPU probers it holds, and no registry naming one
#               (gst_plugins.rs's DENIED, read from the source);
#   tools       the test's own: jq, Xvfb, D-Bus and procps;
#   init, scene, take, export
#               on the fake capture backend: a project, a scene (a screen,
#               a camera, a mic), a 6 s take and its MP4 export, which
#               ffprobe must read as H.264 and AAC;
#   window      the window on a private Xvfb: still running after 30 s,
#               and a screenshot; its renderer and the CRITICAL, warning
#               and error lines of its output are info;
#   fonts       its log says the three bundled fonts resolve (from
#               /usr/share/qrec/fonts, next to /usr/bin);
#   registry    after the take, the export and the window, still no
#               registry names a GPU prober (check.sh's registries step);
#   remove      apt-get remove --purge leaves none of the package's files;
#   lintian     on Debian, Debian's lintian, newer than the builder's
#               Ubuntu one: no error or warning it doesn't override.
#
# packaging/aur/test.sh runs init, scene, take, export, window and fonts
# in an Arch container where pacman installed the AUR package (this
# checkout at /src, the results in /out): they must not need apt.
#
# Results go to $QREC_DEB_DIR/test/<run>/ (summary.txt first, then a log
# per step), the screenshots to $QREC_DEB_DIR/shots/<run>.png. Containers
# run at nice 19 on at most $JOBS CPUs (default 3) and 12 GB. A failed step
# fails the run, and the end of its log is printed. docker stop ends a
# container's step at once (stop, below), and Ctrl-C the runs as well.
set -eu

DEFAULT_RUNS="ubuntu:26.04 ubuntu:26.04:norec debian:testing ubuntu:rolling"

# --- In the container ----------------------------------------------------------

SRC=/src
OUT=/out
SELF=$SRC/packaging/deb/test.sh
CHECK=$SRC/packaging/distros/check.sh
PROJECT=/work/demo

say() { printf '%s\n' "$*" >> "$OUT/summary.txt"; }

# 75 -> 1m15s
duration() { printf '%dm%02ds' $(($1 / 60)) $(($1 % 60)); }

# step NAME SECONDS: runs step_NAME in a shell of its own (timeout can't run
# a function) with a deadline, its output to $OUT/NAME.txt and "ok" or
# "FAIL" to summary.txt. Returns its status. It runs in the background
# while this shell waits for it: a shell runs a trap only once the command
# in the foreground has ended, but a signal ends a wait at once, so stop
# (below) can end the step.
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

# The container's trap for HUP, INT and TERM (Ctrl-C, docker stop), which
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

apt_install() {
	apt-get -o Acquire::Retries=3 install -y --no-install-recommends "$@"
}

# installed PACKAGE: whether dpkg has it installed.
installed() {
	# shellcheck disable=SC2016
	case $(dpkg-query -W -f '${db:Status-Abbrev}' "$1" 2> /dev/null || :) in
		ii*) return 0 ;;
		*) return 1 ;;
	esac
}

step_install() {
	apt-get -o Acquire::Retries=3 update
	# shellcheck disable=SC2016
	before=$(dpkg-query -W -f '${binary:Package}\n' | wc -l)
	began=$(date +%s)
	apt-get -o Acquire::Retries=3 install -y "$RECOMMENDS" "$DEB"
	# shellcheck disable=SC2016
	after=$(dpkg-query -W -f '${binary:Package}\n' | wc -l)
	# shellcheck disable=SC2016
	dpkg-query -W -f '${binary:Package} ${Version}\n' > "$OUT/packages.txt"
	say "info  apt installed $((after - before)) packages in $(duration $(($(date +%s) - began)))"
}

step_recommends() {
	dpkg-deb -f "$DEB" Recommends | tr ',' '\n' \
		| sed -e 's/([^)]*)//g' -e 's/^ *//' -e 's/ *$//' -e '/^$/d' > /tmp/recommends.txt
	got=
	missing=
	while read -r relation; do
		have=
		for package in $(printf '%s\n' "$relation" | tr '|' ' '); do
			if installed "$package"; then
				have=$package
				break
			fi
		done
		if [ -n "$have" ]; then
			got="$got $have"
		else
			missing="$missing $(printf '%s' "$relation" | tr -d ' ')"
		fi
	done < /tmp/recommends.txt
	echo "Recommends: $(tr '\n' ',' < /tmp/recommends.txt | sed 's/,$//; s/,/, /g')"
	echo "installed:${got:- none}"
	say "info  Recommends installed:${got:- none}"
	if [ "$RECOMMENDS" = --install-recommends ] && [ -n "$missing" ]; then
		echo "apt installed the .deb with its Recommends but not$missing: it can't install them here"
		return 1
	fi
}

step_version() {
	# shellcheck disable=SC2016
	version=$(dpkg-query -W -f '${Version}' qrec)
	file=$(dpkg-deb -f "$DEB" Version)
	echo "installed: qrec $version; the .deb: $file"
	[ "$version" = "$file" ] || { echo "apt installed qrec $version, not the .deb's $file"; return 1; }
	qrec=$(command -v qrec) || { echo "no qrec on PATH"; return 1; }
	[ "$qrec" = /usr/bin/qrec ] || { echo "qrec on PATH is $qrec, not /usr/bin/qrec"; return 1; }
	# 0.2.1+git20261220.f45a52c-1 -> 0.2.1, Cargo.toml's version, which
	# qrec --version says.
	upstream=${version%-*}
	said=$(qrec --version)
	echo "qrec --version: $said"
	[ "$said" = "qrec ${upstream%%+*}" ] || { echo "it says '$said', not 'qrec ${upstream%%+*}'"; return 1; }
	say "info  $said, the package $version"
}

step_files() {
	expected=/tmp/expected
	rm -rf "$expected"
	sh "$SRC/data/install.sh" "$expected/usr"
	rm -r "$expected/usr/share/licenses"
	(cd "$expected" && find . -type f | sed 's/^\.//' | sort) > /tmp/expected.txt
	dpkg-query -L qrec > /tmp/owned.txt
	problems=
	for file in /usr/bin/qrec /usr/share/doc/qrec/copyright; do
		grep -qxF "$file" /tmp/owned.txt || problems="$problems
$file isn't the package's"
	done
	[ -x /usr/bin/qrec ] || problems="$problems
/usr/bin/qrec isn't an executable"
	while read -r file; do
		if ! grep -qxF "$file" /tmp/owned.txt; then
			problems="$problems
$file isn't the package's"
		elif [ ! -f "$file" ]; then
			problems="$problems
$file is missing"
		elif ! cmp -s "$expected$file" "$file"; then
			problems="$problems
$file isn't data/install.sh's"
		fi
	done < /tmp/expected.txt
	if ! (cd /usr/share/qrec/fonts && sha256sum -c "$SRC/data/fonts/SHA256SUMS"); then
		problems="$problems
the fonts in /usr/share/qrec/fonts aren't data/fonts/SHA256SUMS's"
	fi
	for folder in /usr/share/licenses/qrec /usr/share/licenses/qrec-fonts; do
		[ ! -e "$folder" ] || problems="$problems
$folder is there: /usr/share/doc/qrec/copyright holds the license texts"
	done
	if [ -n "$problems" ]; then
		printf 'The installed files are wrong:%s\n' "$problems"
		return 1
	fi
	echo "/usr/bin/qrec, /usr/share/doc/qrec/copyright and data/install.sh's $(wc -l < /tmp/expected.txt) files but the licenses:"
	sed 's/^/  /' /tmp/expected.txt
}

step_ldd() {
	ldd /usr/bin/qrec > /tmp/ldd.txt
	cat /tmp/ldd.txt
	if grep -q 'not found' /tmp/ldd.txt; then
		echo "Its Depends leave out:"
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
	apt_install jq xvfb dbus procps
}

step_init() {
	mkdir -p "$PROJECT"
	cd "$PROJECT"
	qrec init
}

step_scene() {
	cd "$PROJECT"
	qrec scene layer add screen --output FAKE-1
	qrec scene layer add camera --device /dev/fake0
	qrec scene audio add mic
	qrec status
}

step_take() {
	cd "$PROJECT"
	qrec record start --json
	sleep 6
	qrec record stop --json
}

step_export() {
	cd "$PROJECT"
	qrec export --json
	mp4=$(find "$PROJECT/exports" -name '*.mp4' | head -n 1)
	[ -n "$mp4" ] || { echo "no MP4 in exports/"; return 1; }
	ffprobe -v error -show_entries \
		stream=codec_type,codec_name,profile,width,height,r_frame_rate:format=duration,size \
		-of default=noprint_wrappers=1 "$mp4" > /tmp/probe.txt
	cat /tmp/probe.txt
	if ! grep -qx 'codec_name=h264' /tmp/probe.txt || ! grep -qx 'codec_name=aac' /tmp/probe.txt; then
		echo "$mp4 isn't H.264 and AAC"
		return 1
	fi
	say "info  export: ${mp4##*/}, $(grep -E '^(codec_name|width|height|duration)=' /tmp/probe.txt | tr '\n' ' ')"
}

step_window() {
	Xvfb :77 -screen 0 1600x1000x24 -nolisten tcp -ac > "$OUT/xvfb.log" 2>&1 &
	xvfb=$!
	i=0
	while [ ! -S /tmp/.X11-unix/X77 ] && [ "$i" -lt 30 ]; do
		sleep 1
		i=$((i + 1))
	done
	if [ ! -S /tmp/.X11-unix/X77 ]; then
		echo "Xvfb didn't start in 30 s, see xvfb.log"
		kill "$xvfb" 2> /dev/null || :
		return 1
	fi
	cd "$PROJECT"
	# GDK_DEBUG=opengl: GTK logs the GL context it makes; GSK_DEBUG=renderer:
	# the renderer it picks.
	DISPLAY=:77 GDK_DEBUG=opengl GSK_DEBUG=renderer dbus-run-session -- qrec --project "$PROJECT" \
		> "$OUT/gui.log" 2>&1 &
	gui=$!
	sleep 30
	status=0
	if kill -0 "$gui" 2> /dev/null; then
		echo "The window runs after 30 s."
	else
		echo "The window exited before 30 s, see gui.log."
		status=1
	fi
	if DISPLAY=:77 timeout 60 ffmpeg -loglevel error -f x11grab -video_size 1600x1000 -i :77 \
		-frames:v 1 -y "$OUT/shot.png"; then
		echo "The screenshot is shot.png."
	else
		echo "No screenshot."
		status=1
	fi
	# Every qrec: the window and any host it started.
	pkill -x qrec || :
	i=0
	while pgrep -x qrec > /dev/null && [ "$i" -lt 10 ]; do
		sleep 1
		i=$((i + 1))
	done
	pkill -9 -x qrec || :
	kill "$gui" 2> /dev/null || :
	kill "$xvfb" 2> /dev/null || :
	# Qrec's own log (its state folder), for the fonts step too.
	cat "$HOME"/.local/state/qrec/gui-*.log > "$OUT/gui-qrec.log" 2> /dev/null || :
	grep -E ' (renderer|gpu): ' "$OUT/gui-qrec.log" | sed -E 's/^.* (renderer|gpu): /info  \1: /' >> "$OUT/summary.txt" || :
	renderer=$(grep -o -E "Using renderer '[A-Za-z]+'" "$OUT/gui.log" | sort -u | tr '\n' ' ')
	say "info  GTK: ${renderer:-no renderer logged}"
	criticals=$(grep -c -E 'CRITICAL|WARNING|ERROR' "$OUT/gui.log" || :)
	say "info  gui.log: $criticals CRITICAL, WARNING or ERROR lines"
	grep -E 'CRITICAL|WARNING|ERROR' "$OUT/gui.log" | head -n 20 | sed 's/^/      /' >> "$OUT/summary.txt" || :
	return "$status"
}

step_fonts() {
	grep -F 'fonts: ' "$OUT/gui-qrec.log" || :
	if ! grep -q -F 'fonts: the three bundled families resolve' "$OUT/gui-qrec.log"; then
		echo "Qrec's log (gui-qrec.log) doesn't say that the three bundled fonts resolve"
		return 1
	fi
}

step_registry() {
	sh "$CHECK" --step registries
}

step_remove() {
	dpkg-query -L qrec > /tmp/owned.txt
	apt-get remove -y --purge qrec
	left=
	while read -r path; do
		{ [ -L "$path" ] || [ -e "$path" ]; } || continue
		# The folders it shares with other packages stay.
		[ -L "$path" ] || [ ! -d "$path" ] || continue
		left="$left $path"
	done < /tmp/owned.txt
	for folder in /usr/share/qrec /usr/share/doc/qrec; do
		[ ! -e "$folder" ] || left="$left $folder"
	done
	# shellcheck disable=SC2016
	status=$(dpkg-query -W -f '${db:Status-Abbrev}' qrec 2> /dev/null || :)
	case $status in
		'' | un* | pn*) ;;
		*) left="$left (dpkg: '$status')" ;;
	esac
	[ -z "$left" ] || { echo "Left after the purge:$left"; return 1; }
	echo "None of its files is left, nor its own folders (dpkg listed $(wc -l < /tmp/owned.txt) paths)."
}

step_lintian() {
	apt_install lintian
	# shellcheck disable=SC2016
	say "info  lintian $(dpkg-query -W -f '${Version}' lintian)"
	lintian --info --display-info --pedantic --show-overrides --fail-on error,warning "$DEB"
}

in_container() {
	trap stop HUP INT TERM
	trap 'chown -R "$HOST_UID:$HOST_GID" "$OUT" 2> /dev/null || :' EXIT
	unset DISPLAY WAYLAND_DISPLAY WAYLAND_SOCKET DBUS_SESSION_BUS_ADDRESS PULSE_SERVER QREC_CAPTURE_BACKEND
	export HOME=/root XDG_RUNTIME_DIR=/tmp/runtime DEBIAN_FRONTEND=noninteractive
	mkdir -p "$XDG_RUNTIME_DIR" && chmod 700 "$XDG_RUNTIME_DIR"
	find "$OUT" -mindepth 1 -delete
	began=$(date +%s)
	# shellcheck source=/dev/null
	. /etc/os-release
	say "host  $PRETTY_NAME, kernel $(uname -r), $JOBS CPUs: ${DEB##*/}, $RECOMMENDS"
	if step install 1800; then
		step recommends 60 || :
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
		step remove 600 || :
		[ "$ID" != debian ] || step lintian 1800 || :
	fi
	say "done  in $(duration $(($(date +%s) - began)))"
}

# --- On the host -----------------------------------------------------------------

host() {
	command -v docker > /dev/null || { echo "test.sh: needs docker" >&2; exit 2; }
	# Ctrl-C reaches docker too, which passes it to the container and returns
	# once that has stopped: then stop, rather than go on to the next run
	# (the shell runs this when docker returns).
	trap 'echo "test.sh: stopped" >&2; exit 1' HUP INT TERM
	here=$(cd "$(dirname "$0")" && pwd)
	repo=$(cd "$here/../.." && pwd)
	work=${QREC_DEB_DIR:-$repo/tmp/deb}
	cpus=${JOBS:-3}
	case ${1:-} in
		*.deb)
			[ -f "$1" ] || { echo "test.sh: no .deb at $1" >&2; exit 2; }
			deb=$1
			shift
			;;
		*)
			deb=$(find "$work/out" -maxdepth 1 -name 'qrec_*.deb' -printf '%T@ %p\n' 2> /dev/null \
				| sort -n | tail -n 1 | cut -d' ' -f2-)
			[ -n "$deb" ] || { echo "test.sh: no .deb in $work/out (packaging/deb/build.sh makes one)" >&2; exit 2; }
			;;
	esac
	deb=$(cd "$(dirname "$deb")" && pwd)/$(basename "$deb")
	# shellcheck disable=SC2086
	[ $# -gt 0 ] || set -- $DEFAULT_RUNS
	mkdir -p "$work/test" "$work/shots"
	failed=
	for run do
		image=${run%:norec}
		apt_option=--install-recommends
		[ "$image" = "$run" ] || apt_option=--no-install-recommends
		name=$(printf '%s' "$run" | tr ':/' '--')
		out=$work/test/$name
		rm -rf "$out" && mkdir -p "$out"
		began=$(date +%s)
		echo "== $run: $(basename "$deb"), $apt_option ($cpus CPUs)"
		docker rm -f "qrec-deb-test-$name" > /dev/null 2>&1 || :
		status=0
		# nice inside the container: the CLI's nice wouldn't reach it.
		docker run --rm --init --name "qrec-deb-test-$name" --cpus="$cpus" --cpu-shares=256 --memory=12g \
			-v "$deb:/opt/deb/$(basename "$deb"):ro" -v "$repo:/src:ro" -v "$out:/out" \
			-e JOBS="$cpus" -e DEB="/opt/deb/$(basename "$deb")" -e RECOMMENDS="$apt_option" \
			-e HOST_UID="$(id -u)" -e HOST_GID="$(id -g)" \
			"$image" nice -n 19 sh /src/packaging/deb/test.sh --in-container || status=$?
		[ ! -f "$out/shot.png" ] || cp "$out/shot.png" "$work/shots/$name.png"
		summary=$out/summary.txt
		took=$(duration $(($(date +%s) - began)))
		if [ -s "$summary" ]; then
			cat "$summary"
			# The end of each failed step's log, so CI's log shows it.
			sed -n 's/^FAIL  \([a-z]*\) .*/\1/p' "$summary" | while read -r failure; do
				echo "-- the end of $failure.txt"
				tail -n 40 "$out/$failure.txt" || :
			done
		fi
		# The container ran to its end, and no step failed.
		if [ "$status" = 0 ] && [ -s "$summary" ] && grep -q '^done ' "$summary" && ! grep -q '^FAIL' "$summary"; then
			echo "== $run: passed in $took"
		else
			echo "== $run: FAILED in $took (the container exited $status; results in $out)"
			failed="$failed $run"
		fi
	done
	[ -z "$failed" ] || { echo "test.sh: failed on:$failed" >&2; exit 1; }
}

case ${1:-} in
	--in-container) in_container ;;
	--step) "step_$(printf '%s' "$2" | tr - _)" ;;
	*) host "$@" ;;
esac
