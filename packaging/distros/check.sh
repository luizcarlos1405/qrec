#!/bin/sh
# Builds Qrec from source on Arch, Debian testing and Ubuntu 26.04 in docker
# containers, as README.md's "From source" does, and checks it there
# (packaging/distros/README.md). CI runs it on each image every week
# (.github/workflows/distros.yml).
#
#   packaging/distros/check.sh [IMAGE...]
#
# The images default to archlinux:latest ubuntu:26.04 debian:testing, run
# one after another. JOBS (default 3) is each container's CPUs, cargo's
# jobs and the tests' threads. Everything goes under QREC_DISTROS_DIR
# (default tmp/distros): each image's results in <image>/out/ (summary.txt
# first, then a log per step), its build in <image>/target/ (emptied at the
# end unless QREC_DISTROS_KEEP=1) and cargo's downloads, which the images
# share, in cargo-home/. docker stop ends a container's step at once (stop,
# below), and Ctrl-C the run as well.
#
# For each image a container installs the build and run lists
# (packaging/distros/arch-*.txt with pacman, apt-*.txt with apt-get and no
# recommends) and runs these steps:
#
#   deps     the two lists, and jq (ca-certificates and procps too on apt);
#   build    cargo build --release --locked;
#   install  the binary in /usr/local/bin and data/install.sh's files under
#            /usr/local (the fonts checked by their sha256s), then
#            qrec --version;
#   doctor   qrec doctor, text and JSON, without a display, session bus or
#            sound server. It must exit 0 with screens and audio off, no
#            required check failed and DOCTOR_OK's checks passed. pactl
#            must fail with "can't reach the sound server": it is
#            installed, runs and is new enough, and the sound server is the
#            desktop's. GStreamer must scan the distribution's plugin
#            folder through Qrec's copy without the GPU probers it holds,
#            and no registry may name one;
#   tests    the headless tests of the CLI and its data (TESTS), with one
#            plugin folder without the probers and one registry for every
#            process they start;
#   hints    cli.rs's the_doctors_hints_name_packages_this_distribution_has
#            (ignored elsewhere): every package the doctor's hints name here
#            exists and ships what it is named for.
#
# Then a fresh container of the same image installs the run list alone,
# gets the built binary and data/install.sh's files, and checks that ldd
# finds every library, qrec --version, and the doctor as above
# (run-list-deps, run-list-install, run-list-ldd, run-list-doctor).
#
# The containers see this checkout read-only and get no device, display,
# session bus or sound server; they run at nice 19 on at most JOBS CPUs
# and 12 GB. Without a GPU node there, the distribution's GPU probers can't
# reach one, but nothing scans them anyway: Qrec's filter leaves them out
# (A§8.10) and the tests get a folder without them.
#
# packaging/deb/test.sh and packaging/aur/test.sh run two of these steps
# where they installed their package (this checkout at /src, the results
# in /out): run-list-doctor, on what apt or pacman installed with the
# package, and registries, last.
set -eu

DEFAULT_IMAGES="archlinux:latest ubuntu:26.04 debian:testing"

# The headless tests of the CLI and its data: qrec-cli's parse (pure) and
# exec (a fake host), qrec's cli (the binary, with ffmpeg fixtures) and
# preview, qrec-shell's plans_ffmpeg (ffmpeg runs every planned argv) and
# qrec-gui's package_data. The GUI's suites need a nested compositor, and
# qrec-core's tests don't depend on the distribution.
TESTS="-p qrec-cli --test parse --test exec -p qrec --test cli --test preview
	-p qrec-shell --test plans_ffmpeg -p qrec-gui --test package_data"

# The doctor's checks that must pass in a container (doctor.rs's ids):
# what records and exports on the CPU, all but the screens' (no display)
# and pactl's (no sound server). The VA-API ones can't pass without a GPU
# node, and the OpenH264 ones are needed only without x264. The .deb's
# and the AUR package's tests hold the installed package to them too.
DOCTOR_OK="gstreamer ges gst.compositor gst.videorate gst.gtk4paintablesink gst.h264dec
	gst.matroskademux gst.flacdec gst.v4l2src gst.pulsesrc gst.x264enc gst.h264parse
	gst.matroskamux gst.flacenc ffmpeg ffprobe ffmpeg.decoders ffmpeg.demuxers
	ffmpeg.libx264 ffmpeg.aac ffmpeg.pcm_s16le ffmpeg.libvpx-vp9 ffmpeg.libopus
	ffmpeg.libsvtav1"

# --- In the containers ---------------------------------------------------------

SRC=/src
OUT=/out
SELF=$SRC/packaging/distros/check.sh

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

# A list's packages, one per line (the lists' reader: '#' starts a comment).
list() { sed -e 's/#.*//' "$SRC/packaging/distros/$1" | tr -s ' \t' '\n' | sed '/^$/d'; }

# Which lists the image takes: arch (pacman) or apt (Debian and Ubuntu).
lists() {
	if command -v pacman > /dev/null 2>&1; then
		echo arch
	elif command -v apt-get > /dev/null 2>&1; then
		echo apt
	else
		echo "check.sh: the image has neither pacman nor apt-get" >&2
		return 1
	fi
}

# install_packages NAME...: from the image's repositories, without their
# recommends (the lists must stand on their own).
install_packages() {
	kind=$(lists)
	case $kind in
		arch)
			# The keyring first, for an image older than a packager's key.
			pacman -Sy --noconfirm --needed archlinux-keyring
			pacman -Su --noconfirm --needed "$@"
			;;
		apt)
			apt-get -o Acquire::Retries=3 update
			DEBIAN_FRONTEND=noninteractive apt-get -o Acquire::Retries=3 install -y \
				--no-install-recommends "$@"
			;;
	esac
}

# The GPU probers Qrec never lets GStreamer scan, one per line:
# gst_plugins.rs's DENIED, the one list (its length must match the names
# read).
denied() {
	file=$SRC/crates/qrec-shell/src/gst_plugins.rs
	count=$(sed -n 's/^pub const DENIED: \[&str; \([0-9]*\)] = \[$/\1/p' "$file")
	names=$(awk '/^pub const DENIED:/ { on = 1; next } on && /^];/ { exit } on' "$file" |
		sed -n 's/^ *"\([^"]*\)",$/\1/p')
	found=$(printf '%s\n' "$names" | grep -c . || :)
	if [ -z "$count" ] || [ "$found" != "$count" ]; then
		echo "check.sh: can't read DENIED in $file (${count:-no} declared, $found read)" >&2
		return 1
	fi
	printf '%s\n' "$names"
}

# The distribution's GStreamer plugin folder: the one with GStreamer's core
# elements (the run-list container has no pkg-config to ask).
plugin_dir() {
	core=$(find /usr/lib -name libgstcoreelements.so -path '*/gstreamer-1.0/*' | head -n 1)
	[ -n "$core" ] || { echo "check.sh: no libgstcoreelements.so under /usr/lib" >&2; return 1; }
	dirname "$core"
}

# probers_in FOLDER: the GPU probers it holds, on one line.
probers_in() {
	all=$(denied) || return 1
	present=
	for name in $all; do
		[ ! -e "$1/$name" ] || present="$present $name"
	done
	printf '%s\n' "${present# }"
}

# registries_clean FOLDER: the GStreamer registries under FOLDER (there must
# be one) name no GPU prober, so no process scanned one.
registries_clean() {
	all=$(denied) || return 1
	registries=$(find "$1" -name '*registry*.bin')
	[ -n "$registries" ] || { echo "no GStreamer registry under $1"; return 1; }
	bad=
	for file in $registries; do
		for name in $all; do
			! grep -q -a -F "$name" "$file" || bad="$bad $file ($name)"
		done
	done
	[ -z "$bad" ] || { echo "registries naming GPU probers:$bad"; return 1; }
	printf 'no GPU prober in %s\n' "$registries"
}

# doctor QREC [ARG...]: its doctor as on a machine without a desktop
# session.
doctor() {
	qrec=$1
	shift
	mkdir -p /tmp/runtime && chmod 700 /tmp/runtime
	env -u DISPLAY -u WAYLAND_DISPLAY -u DBUS_SESSION_BUS_ADDRESS -u PULSE_SERVER \
		-u QREC_CAPTURE_BACKEND XDG_RUNTIME_DIR=/tmp/runtime "$qrec" "$@" doctor
}

# doctor_checks REPORT: what the doctor must say in a container (the
# doctor step, above); prints what it got wrong.
doctor_checks() {
	# shellcheck source=/dev/null
	. /etc/os-release
	plugins=$(plugin_dir) || return 1
	probers=$(probers_in "$plugins") || return 1
	echo "GStreamer's plugins: $plugins, with the GPU probers ${probers:-(none)}"
	cat > /tmp/doctor.jq << 'EOF'
. as $reply
| (if .ok then .data else .error.details end) as $r
| ($want | [splits("\\s+")] | map(select(length > 0))) as $want
| ($probers | [splits(" +")] | map(select(length > 0))) as $probers
| [$r.checks[] | select(.id == "pactl")][0] as $pactl
| [$r.va.startup[]? | select(startswith("GStreamer scans "))] as $scans
| (if $reply.ok then empty else "the report isn't ok" end),
  (if $r.platform.distro == $family then empty
   else "the distribution is \($r.platform.distro), not \($family)" end),
  (if $r.platform.nixShell == false and $r.platform.appImage == null
      and $r.platform.sandbox == "none" then empty
   else "not a plain install: \($r.platform)" end),
  ($r.checks[] | select(.required and (.ok | not)) | "\(.id) is required and failed: \(.detail)"),
  ([$r.featuresOff[].feature] as $off
   | if $off == ["screens", "audio"] then empty
     else "the features off are \($off), not screens and audio" end),
  ($want[] as $id
   | [$r.checks[] | select(.id == $id)][0] as $check
   | if $check == null then "no \($id) check"
     elif $check.ok then empty
     else "\($id) failed: \($check.detail)" end),
  (if $pactl == null then "no pactl check"
   elif ($pactl.ok | not) and ($pactl.detail | contains("can't reach the sound server")) then empty
   else "pactl: \($pactl.detail) (expected: can't reach the sound server)" end),
  (if $probers == [] then
     (if $scans == [] then empty else "a copy of a folder without GPU probers: \($scans)" end)
   elif any($scans[]; contains(": \($plugins) without ")
       and (. as $note | all($probers[]; . as $name | $note | contains($name))))
   then empty
   else "no note that GStreamer scans \($plugins) without \($probers | join(", ")): \($r.va.startup)"
   end)
EOF
	problems=$(jq -r --arg family "$ID" --arg want "$DOCTOR_OK" --arg plugins "$plugins" \
		--arg probers "$probers" -f /tmp/doctor.jq "$1") || return 1
	if ! registries=$(registries_clean /root/.cache); then
		problems="$problems${problems:+
}$registries"
	fi
	if [ -n "$problems" ]; then
		printf 'The doctor got these wrong:\n%s\n' "$problems"
		return 1
	fi
	printf 'The doctor says what it must.\n%s\n' "$registries"
}

# data/install.sh's files under /usr/local, the GUI's fonts checked by their
# sha256s, then the qrec on PATH.
install_data() {
	sh "$SRC/data/install.sh" /usr/local
	(cd /usr/local/share/qrec/fonts && sha256sum -c "$SRC/data/fonts/SHA256SUMS")
	[ "$(command -v qrec)" = /usr/local/bin/qrec ] || { echo "qrec on PATH isn't /usr/local/bin/qrec"; return 1; }
	qrec --version
	say "info  $(qrec --version)"
}

# The tests' GStreamer: one folder of links to the distribution's plugins
# but the GPU probers, and one registry, for every process they start.
# TestEnv passes GST_* through, and Qrec keeps both: the folder holds no
# prober to leave out.
gst_env() {
	export GST_PLUGIN_SYSTEM_PATH_1_0=/tmp/qrec-gst/plugins GST_REGISTRY_1_0=/tmp/qrec-gst/registry.bin
	[ ! -d "$GST_PLUGIN_SYSTEM_PATH_1_0" ] || return 0
	plugins=$(plugin_dir)
	names=$(denied)
	all=" $(printf '%s\n' "$names" | tr '\n' ' ')"
	mkdir -p "$GST_PLUGIN_SYSTEM_PATH_1_0"
	for path in "$plugins"/*; do
		name=${path##*/}
		case $all in
			*" $name "*) ;;
			*) ln -s "$path" "$GST_PLUGIN_SYSTEM_PATH_1_0/$name" ;;
		esac
	done
	echo "GST_PLUGIN_SYSTEM_PATH_1_0: $plugins without $(probers_in "$plugins")"
}

step_deps() {
	kind=$(lists)
	# shellcheck disable=SC2046
	case $kind in
		arch) install_packages $(list arch-build.txt) $(list arch-run.txt) jq ;;
		apt) install_packages $(list apt-build.txt) $(list apt-run.txt) ca-certificates jq procps ;;
	esac
}

step_build() {
	cd "$SRC"
	cargo build --release --locked
}

# README's install, and a copy of the binary for the run-list container
# (the tests build /target/release/qrec again, with their features).
step_install() {
	install -D -m 755 /target/release/qrec /usr/local/bin/qrec
	install -D -m 755 /target/release/qrec /stage/qrec
	install_data
}

step_doctor() {
	status=0
	doctor qrec || status=$?
	doctor qrec --json > "$OUT/doctor.json" || status=$?
	[ "$status" = 0 ] || echo "qrec doctor exited $status"
	doctor_checks "$OUT/doctor.json" || status=1
	return "$status"
}

step_tests() {
	gst_env
	cd "$SRC"
	# shellcheck disable=SC2086
	cargo test --release --locked --no-run $TESTS
	# The registry before the tests' processes start, from the binary they
	# run. Qrec makes no copy of the tests' folder: it holds no prober.
	doctor /target/release/qrec --json > /tmp/qrec-gst/doctor.json || :
	if jq -e '[(.data // .error.details).va.startup[]? | select(startswith("GStreamer scans "))]
		| length > 0' /tmp/qrec-gst/doctor.json > /dev/null; then
		echo "Qrec copied the tests' plugin folder:"
		jq '(.data // .error.details).va.startup' /tmp/qrec-gst/doctor.json
		return 1
	fi
	status=0
	# shellcheck disable=SC2086
	INSTA_UPDATE=no cargo test --release --locked --no-fail-fast $TESTS || status=$?
	registries_clean /tmp/qrec-gst || status=1
	return "$status"
}

step_hints() {
	gst_env
	cd "$SRC"
	status=0
	# shellcheck disable=SC2086
	cargo test --release --locked $TESTS -- --ignored --exact --show-output \
		the_doctors_hints_name_packages_this_distribution_has > /tmp/hints.txt 2>&1 || status=$?
	cat /tmp/hints.txt
	# It ran: a renamed test would pass by running none.
	grep -q '^test the_doctors_hints_name_packages_this_distribution_has \.\.\. ok$' /tmp/hints.txt ||
		status=1
	return "$status"
}

step_run_list_deps() {
	kind=$(lists)
	# shellcheck disable=SC2046
	install_packages $(list "$kind-run.txt")
}

step_run_list_install() {
	install -D -m 755 /stage/qrec /usr/local/bin/qrec
	install_data
}

step_run_list_ldd() {
	ldd /usr/local/bin/qrec > /tmp/ldd.txt
	cat /tmp/ldd.txt
	if grep -q 'not found' /tmp/ldd.txt; then
		echo "The run list leaves out:"
		grep 'not found' /tmp/ldd.txt
		return 1
	fi
	echo "ldd finds each of the $(grep -c '=>' /tmp/ldd.txt) libraries."
}

step_run_list_doctor() {
	status=0
	doctor qrec || status=$?
	doctor qrec --json > "$OUT/run-list-doctor.json" || status=$?
	[ "$status" = 0 ] || echo "qrec doctor exited $status"
	# jq only now: the doctor ran with the run list alone.
	kind=$(lists)
	case $kind in
		arch) pacman -S --noconfirm --needed jq ;;
		apt) DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends jq ;;
	esac
	doctor_checks "$OUT/run-list-doctor.json" || status=1
	return "$status"
}

# Not a step of this script's: packaging/deb/test.sh's and
# packaging/aur/test.sh's last, after their take, export and window
# started GStreamer again.
step_registries() {
	registries_clean /root/.cache
}

versions() {
	gtk=$(pkg-config --modversion gtk4 || echo '?')
	adwaita=$(pkg-config --modversion libadwaita-1 || echo '?')
	gst=$(pkg-config --modversion gstreamer-1.0 || echo '?')
	ges=$(pkg-config --modversion gst-editing-services-1.0 || echo '?')
	say "info  $(rustc --version), GTK $gtk, libadwaita $adwaita, GStreamer $gst, GES $ges"
	say "info  $(ffmpeg -version | sed -n '1s/ Copyright.*//p')"
}

in_container() {
	trap stop HUP INT TERM
	trap 'chown -R "$HOST_UID:$HOST_GID" /out /cargo /target /stage 2> /dev/null || :' EXIT
	unset DISPLAY WAYLAND_DISPLAY WAYLAND_SOCKET DBUS_SESSION_BUS_ADDRESS
	export CARGO_HOME=/cargo CARGO_TARGET_DIR=/target CARGO_BUILD_JOBS="$JOBS" CARGO_INCREMENTAL=0 \
		CARGO_TERM_COLOR=never RUST_BACKTRACE=1 RUST_TEST_THREADS="$JOBS" HOME=/root
	find "$OUT" /stage -mindepth 1 -delete
	began=$(date +%s)
	# shellcheck source=/dev/null
	. /etc/os-release
	say "host  $PRETTY_NAME, kernel $(uname -r), $JOBS CPUs"
	if step deps 1800; then
		versions
		if step build 3600; then
			step install 300 || :
			step doctor 600 || :
			step tests 5400 || :
			step hints 1800 || :
		fi
	fi
	[ "${QREC_DISTROS_KEEP:-0}" = 1 ] || find /target -mindepth 1 -delete
	[ -f /stage/qrec ] || say "skip  the run list alone: no binary"
	say "done  build and tests in $(duration $(($(date +%s) - began)))"
}

run_list() {
	trap stop HUP INT TERM
	trap 'chown -R "$HOST_UID:$HOST_GID" /out /stage 2> /dev/null || :' EXIT
	unset DISPLAY WAYLAND_DISPLAY WAYLAND_SOCKET DBUS_SESSION_BUS_ADDRESS
	export HOME=/root
	began=$(date +%s)
	say "host  a fresh container, the run list alone"
	if step run-list-deps 1800 && step run-list-install 300; then
		step run-list-ldd 120 || :
		step run-list-doctor 900 || :
	fi
	[ "${QREC_DISTROS_KEEP:-0}" = 1 ] || rm -f /stage/qrec
	say "done  the run list alone in $(duration $(($(date +%s) - began)))"
}

# --- On the host ---------------------------------------------------------------

host() {
	command -v docker > /dev/null || { echo "check.sh: needs docker" >&2; exit 2; }
	# Ctrl-C reaches docker too, which passes it to the container and returns
	# once that has stopped: then stop, rather than go on to the next image
	# (the shell runs this when docker returns).
	trap 'echo "check.sh: stopped" >&2; exit 1' HUP INT TERM
	here=$(cd "$(dirname "$0")" && pwd)
	repo=$(cd "$here/../.." && pwd)
	work=${QREC_DISTROS_DIR:-$repo/tmp/distros}
	cpus=${JOBS:-3}
	keep=${QREC_DISTROS_KEEP:-0}
	# shellcheck disable=SC2086
	[ $# -gt 0 ] || set -- $DEFAULT_IMAGES
	mkdir -p "$work/cargo-home"
	failed=
	for image do
		name=$(printf '%s' "$image" | tr ':/' '--')
		dir=$work/$name
		# Created here, so they are yours; the containers write into them,
		# delete what they wrote before and give you what they write.
		mkdir -p "$dir/out" "$dir/target" "$dir/stage"
		# A run of this image that was stopped may still be ending: it would
		# take the names and write where these will.
		docker rm -f "qrec-distros-$name" "qrec-distros-$name-run-list" > /dev/null 2>&1 || :
		began=$(date +%s)
		echo "== $image: deps, build, install, doctor, tests, hints ($cpus CPUs)"
		# The first container empties out/ and stage/ as it starts, so its
		# exit status says whether what they hold is this run's.
		first=0
		docker run --rm --init --name "qrec-distros-$name" --cpus="$cpus" --cpu-shares=256 --memory=12g \
			-v "$repo:/src:ro" -v "$work/cargo-home:/cargo" -v "$dir/target:/target" \
			-v "$dir/stage:/stage" -v "$dir/out:/out" \
			-e JOBS="$cpus" -e QREC_DISTROS_KEEP="$keep" -e HOST_UID="$(id -u)" -e HOST_GID="$(id -g)" \
			"$image" nice -n 19 sh /src/packaging/distros/check.sh --in-container || first=$?
		second=skipped
		if [ "$first" = 0 ] && [ -f "$dir/stage/qrec" ]; then
			echo "== $image: the run list alone"
			second=0
			docker run --rm --init --name "qrec-distros-$name-run-list" --cpus="$cpus" --cpu-shares=256 \
				--memory=12g -v "$repo:/src:ro" -v "$dir/stage:/stage" -v "$dir/out:/out" \
				-e QREC_DISTROS_KEEP="$keep" -e HOST_UID="$(id -u)" -e HOST_GID="$(id -g)" \
				"$image" nice -n 19 sh /src/packaging/distros/check.sh --run-list || second=$?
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
		if [ "$first" = 0 ] && [ "$second" = 0 ] && [ -s "$summary" ] && ! grep -q '^FAIL' "$summary"; then
			echo "== $image: passed in $took"
		else
			echo "== $image: FAILED in $took (the containers exited $first and $second; results in $dir/out)"
			failed="$failed $image"
		fi
	done
	[ -z "$failed" ] || { echo "check.sh: failed on:$failed" >&2; exit 1; }
}

case ${1:-} in
	--in-container) in_container ;;
	--run-list) run_list ;;
	--step) "step_$(printf '%s' "$2" | tr - _)" ;;
	*) host "$@" ;;
esac
