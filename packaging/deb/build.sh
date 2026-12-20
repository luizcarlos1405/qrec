#!/bin/sh
# Builds Qrec's .deb in an Ubuntu 26.04 container (packaging/deb/README.md).
#
#   packaging/deb/build.sh                    the .deb, in $QREC_DEB_DIR/out
#   packaging/deb/build.sh --source TARBALL   the same, from this checkout's
#                                             vendored source tarball
#   packaging/deb/build.sh --builder          (re)makes the builder image only
#
# One package for Ubuntu 26.04 and newer and Debian testing. It is built on
# the older of the two, so that the minimum versions dpkg-shlibdeps writes
# hold on both (their library packages have the same names), and from the
# vendored source tarball, the bytes the AUR package builds from too.
# packaging/source-tarball.sh makes it from HEAD, or from the tracked files
# as they are when they changed since HEAD (git stash create; untracked files
# aren't in it until git add), with the dev shell's cargo, GNU tar and xz.
# --source takes one made already, such as CI's source job's, and then the
# host needs only docker, git, tar and xz. In a checkout it must be HEAD's,
# the commit the tarball names (git get-tar-commit-id), since the .deb's
# version and date are HEAD's.
#
# The first run makes the builder image: ubuntu:26.04 with dpkg-dev,
# debhelper, lintian and the Build-Depends of the tarball's
# packaging/deb/debian/control (apt-get build-dep). Each build then runs a
# container from it with no network: it unpacks the tarball, makes
# packaging/deb/debian its debian/ and writes debian/changelog for this
# version, and runs dpkg-buildpackage -b (debian/rules: Ubuntu's cargo builds
# every crate from vendor/). Then it checks what the .deb holds and depends on
# and runs lintian, which fails the build on an error or a warning that
# debian/qrec.lintian-overrides doesn't list.
#
# Containers run at nice 19 on at most $JOBS CPUs (default 3) and 12 GB, and
# write only under $QREC_DEB_DIR (default: <repo>/tmp/deb), owned by you:
# out/ holds the .deb, qrec_<version>-1_<arch>.deb, with its .sha256, its
# .build.txt (what built it) and its .lintian.txt; source/ the tarball this
# script made; builder/ the control file the builder image was made from.
# DEB_BUILD_OPTIONS=nocheck skips qrec-core's tests.
set -eu

# ubuntu:26.04 of 2026-12-19 (26.04.1).
UBUNTU_IMAGE=docker.io/library/ubuntu@sha256:a8417def3fc37c2d8cf513fe69ef871d415a45a27847779fae461c5047710edd
# What the builder installs besides the Build-Depends: xz-utils unpacks the
# tarball. A change here, in the image or in debian/control's source
# paragraph makes a new builder image (its tag is their hash).
BUILDER_PACKAGES="dpkg-dev debhelper lintian xz-utils"
JOBS=${JOBS:-3}

log() { printf '\033[1;34m==> %s\033[0m\n' "$*" >&2; }
die() { printf '\033[1;31mbuild.sh: %s\033[0m\n' "$*" >&2; exit 1; }
duration() { printf '%dm%02ds' $(($1 / 60)) $(($1 % 60)); }

# --- In the container: the builder image ------------------------------------

prepare_builder() {
	export DEBIAN_FRONTEND=noninteractive
	apt-get -o Acquire::Retries=3 update
	# shellcheck disable=SC2086
	apt-get -o Acquire::Retries=3 install -y --no-install-recommends $BUILDER_PACKAGES
	# debian/control's Build-Depends (mounted at /opt/qrec-deb/debian).
	(cd /opt/qrec-deb && apt-get -o Acquire::Retries=3 build-dep -y --no-install-recommends ./)
	apt-get clean
	rm -rf /var/lib/apt/lists/*
	mkdir -p /opt/qrec-deb-builder
	# shellcheck disable=SC2016
	dpkg-query -W -f '${binary:Package} ${Version}\n' > /opt/qrec-deb-builder/packages.txt
	date -u +%Y-%m-%dT%H:%M:%SZ > /opt/qrec-deb-builder/made
}

# --- In the container: build it ---------------------------------------------

# check_deb DEB TREE: what the .deb holds and asks for, against the tree it
# was built from.
check_deb() {
	deb=$1
	tree=$2
	# Debian's lintian rejects zstd members, Ubuntu's dpkg-deb default.
	ar t "$deb" | grep -qx data.tar.xz || die "$deb's data isn't xz: $(ar t "$deb" | tr '\n' ' ')"
	files=/build/files
	expected=/build/expected
	rm -rf "$files" "$expected"
	dpkg-deb -x "$deb" "$files"
	[ -x "$files/usr/bin/qrec" ] || die "the .deb has no /usr/bin/qrec"
	# Every file data/install.sh installs, byte for byte, but the license
	# texts: debian/copyright holds them, and usr/share/licenses is gone.
	sh "$tree/data/install.sh" "$expected/usr"
	rm -r "$expected/usr/share/licenses"
	(cd "$expected" && find . -type f | sort) > /build/expected.txt
	while read -r file; do
		cmp -s "$expected/$file" "$files/$file" || die "the .deb's ${file#.} isn't data/install.sh's"
	done < /build/expected.txt
	[ ! -e "$files/usr/share/licenses" ] || die "the .deb has /usr/share/licenses: debian/copyright holds the licenses"
	for doc in copyright changelog.gz changelog.Debian.gz; do
		[ -f "$files/usr/share/doc/qrec/$doc" ] || die "the .deb has no /usr/share/doc/qrec/$doc"
	done
	# The fonts are upstream's files (data/fonts/SHA256SUMS).
	(cd "$files/usr/share/qrec/fonts" && sha256sum -c --quiet "$tree/data/fonts/SHA256SUMS") \
		|| die "the .deb's fonts aren't the ones data/fonts/SHA256SUMS names"
	# Depends and Recommends hold every package the apt run list names
	# (packaging/distros/apt-run.txt, README's): its libraries come from
	# ${shlibs:Depends}, the plugins and programs from debian/control.
	relations=$(dpkg-deb -f "$deb" Depends Recommends | sed 's/^[A-Za-z-]*: //' | tr ',' '\n' \
		| sed -e 's/([^)]*)//g' -e 's/^ *//' -e 's/ *$//')
	missing=
	for package in $(sed -e 's/#.*//' "$tree/packaging/distros/apt-run.txt" | tr -s ' \t' '\n' | sed '/^$/d'); do
		printf '%s\n' "$relations" | grep -qxF "$package" || missing="$missing $package"
	done
	[ -z "$missing" ] || die "the .deb's Depends and Recommends lack the apt run list's$missing"
	# It runs here, with the builder's libraries, and says its version.
	said=$("$files/usr/bin/qrec" --version) || die "usr/bin/qrec --version failed"
	[ "$said" = "qrec $QREC_VERSION" ] || die "usr/bin/qrec --version says '$said', not 'qrec $QREC_VERSION'"
	log "Checked: $(wc -l < /build/expected.txt) files of data/install.sh, the docs, no share/licenses, the fonts' sums, the apt run list in Depends and Recommends, '$said'"
	rm -rf "$files" "$expected"
}

build_deb() {
	began=$(date +%s)
	version=$QREC_UPSTREAM-1
	name=qrec_${version}_$(dpkg --print-architecture).deb
	tree=/build/qrec-$QREC_VERSION
	# out/ holds this build's files alone, and none until it has passed.
	rm -f /out/qrec_*
	mkdir -p /build
	log "Unpacking $QREC_SOURCE"
	tar -x -J -f /opt/qrec-source.tar.xz -C /build
	[ -f "$tree/Cargo.toml" ] || die "$QREC_SOURCE holds no qrec-$QREC_VERSION/"
	[ -d "$tree/vendor" ] && [ -f "$tree/.cargo/config.toml" ] \
		|| die "$QREC_SOURCE has no vendor/: packaging/source-tarball.sh makes the tarball"
	cp -a "$tree/packaging/deb/debian" "$tree/debian"
	maintainer=$(sed -n 's/^Maintainer: //p' "$tree/debian/control")
	[ -n "$maintainer" ] || die "debian/control names no Maintainer"
	cat > "$tree/debian/changelog" <<EOF
qrec ($version) unstable; urgency=medium

  * Qrec $QREC_UPSTREAM.
    What changed is in /usr/share/doc/qrec/changelog.gz.

 -- $maintainer  $QREC_DATE
EOF
	log "dpkg-buildpackage -b ($JOBS jobs)"
	(cd "$tree" && DEB_BUILD_OPTIONS="parallel=$JOBS ${DEB_BUILD_OPTIONS:-}" dpkg-buildpackage -b -us -uc)
	[ -f "/build/$name" ] || die "dpkg-buildpackage made no $name"
	built=$(date +%s)
	check_deb "/build/$name" "$tree"

	log "lintian $(dpkg-query -W -f '${Version}' lintian)"
	if ! lintian --info --display-info --pedantic --show-overrides --fail-on error,warning \
		"/build/$name" > "/build/$name.lintian.txt" 2>&1; then
		cat "/build/$name.lintian.txt" >&2
		cp "/build/$name.lintian.txt" /out/
		die "lintian failed: fix the package, or override the tag with its reason in packaging/deb/debian/qrec.lintian-overrides"
	fi
	cat "/build/$name.lintian.txt" >&2

	# What built it, for bug reports.
	{
		printf 'Qrec %s, the .deb %s, built %s\n' "$QREC_UPSTREAM" "$version" "$(date -u +%Y-%m-%dT%H:%M:%SZ)"
		printf 'Source: %s, sha256 %s\n' "$QREC_SOURCE" "$(sha256sum < /opt/qrec-source.tar.xz | cut -d' ' -f1)"
		printf 'Image: %s\n' "$UBUNTU_IMAGE"
		printf 'Builder: %s, made %s\n' "$QREC_BUILDER" "$(cat /opt/qrec-deb-builder/made)"
		printf '%s; %s\n' "$(rustc -V)" "$(cargo -V)"
		# shellcheck disable=SC2016
		printf 'dpkg %s, debhelper %s, lintian %s\n' "$(dpkg-query -W -f '${Version}' dpkg)" \
			"$(dpkg-query -W -f '${Version}' debhelper)" "$(dpkg-query -W -f '${Version}' lintian)"
		dpkg-deb -f "/build/$name" Package Version Architecture Installed-Size Depends Recommends Suggests
		printf 'Build packages:\n'
		sed 's/^/  /' /opt/qrec-deb-builder/packages.txt
	} > "/build/$name.build.txt"
	(cd /build && sha256sum "$name" > "$name.sha256")
	mv "/build/$name" "/build/$name.sha256" "/build/$name.build.txt" "/build/$name.lintian.txt" /out/
	log "$(du -h "/out/$name" | cut -f1) $name: built in $(duration $((built - began))), checked in $(duration $(($(date +%s) - built)))"
}

# --- On the host -------------------------------------------------------------

host() {
	here=$(cd "$(dirname "$0")" && pwd)
	repo=$(cd "$here/../.." && pwd -P)
	work=${QREC_DEB_DIR:-$repo/tmp/deb}
	mode=deb
	source=
	while [ $# -gt 0 ]; do
		case $1 in
			--builder) mode=builder ;;
			--source)
				[ $# -ge 2 ] || die "--source needs the tarball"
				source=$2
				shift
				;;
			--source=*) source=${1#--source=} ;;
			*) die "usage: packaging/deb/build.sh [--source TARBALL | --builder]" ;;
		esac
		shift
	done
	command -v docker >/dev/null || die "docker is needed"
	began=$(date +%s)
	mkdir -p "$work/builder/debian" "$work/out"
	work=$(cd "$work" && pwd)

	# The version: Cargo.toml's at a release, the tag v<version> with nothing
	# changed (qrec_<version>-1_<arch>.deb); any other build adds the commit
	# after a +, so that it sorts after the release it follows and before the
	# next one.
	version=$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version *= *"\([^"]*\)".*/\1/p' "$repo/Cargo.toml")
	case $version in
		'' | *[!0-9A-Za-z.]*) die "Cargo.toml's version, '$version', isn't one a .deb can carry here (digits, letters and dots)" ;;
	esac
	if [ "${GITHUB_REF_TYPE:-}" = tag ] && [ "${GITHUB_REF_NAME:-}" != "v$version" ]; then
		die "the tag ${GITHUB_REF_NAME:-} isn't v$version, Cargo.toml's version"
	fi
	upstream=$version
	date=$(date -R)
	rev=
	top=$(git -C "$repo" rev-parse --show-toplevel 2>/dev/null) || top=
	if [ -n "$top" ] && [ "$(cd "$top" && pwd -P)" = "$repo" ]; then
		rev=HEAD
		commit=$(git -C "$repo" rev-parse --short HEAD)
		stamp=$(git -C "$repo" log -1 --format=%cd --date=format:%Y%m%d)
		# debian/changelog's date (and so the files' dates in the .deb): the
		# commit's, as date -R writes it.
		date=$(LC_ALL=C git -C "$repo" log -1 --format=%cd --date='format:%a, %d %b %Y %H:%M:%S %z')
		if [ -z "$source" ] && [ -n "$(git -C "$repo" status --porcelain --untracked-files=no)" ]; then
			# The tracked files as they are, as a commit of their own.
			rev=$(git -C "$repo" stash create) && [ -n "$rev" ] || die "git stash create failed"
			upstream=$version+git$stamp.$commit.dirty
			date=$(date -R)
		elif ! { [ "${GITHUB_REF_TYPE:-}" = tag ] && [ "${GITHUB_REF_NAME:-}" = "v$version" ]; } \
			&& ! git -C "$repo" describe --exact-match --tags --match "v$version" HEAD >/dev/null 2>&1; then
			upstream=$version+git$stamp.$commit
		fi
	fi

	# The source, and the control file the builder image is made from.
	if [ "$mode" = builder ]; then
		cp "$here/debian/control" "$work/builder/debian/control"
	else
		if [ -n "$source" ]; then
			[ -f "$source" ] || die "no tarball at $source"
			tarball=$(cd "$(dirname "$source")" && pwd)/$(basename "$source")
			# The version, its +git label and the changelog's date are HEAD's
			# (above), so the tarball must be HEAD's too. source-tarball.sh
			# writes its commit in it, where git get-tar-commit-id reads it.
			if [ -n "$rev" ]; then
				head=$(git -C "$repo" rev-parse HEAD)
				made_from=$(xz -dc "$tarball" 2>/dev/null | git get-tar-commit-id 2>/dev/null) || made_from=
				[ -n "$made_from" ] || die "$tarball names no commit: give the one packaging/source-tarball.sh makes of HEAD, $head"
				[ "$made_from" = "$head" ] || die "$tarball is commit $made_from's, not HEAD's ($head): the .deb would carry HEAD's version and date, so give HEAD's tarball, or check out $made_from"
			fi
		else
			[ -n "$rev" ] || die "$repo isn't a git checkout: give its vendored source tarball with --source"
			log "The vendored source tarball of $rev (packaging/source-tarball.sh)"
			tarball=$(sh "$repo/packaging/source-tarball.sh" "$rev" "$work/source")
		fi
		tar -x -J -O -f "$tarball" --occurrence=1 "qrec-$version/packaging/deb/debian/control" \
			> "$work/builder/debian/control" 2>/dev/null && [ -s "$work/builder/debian/control" ] \
			|| die "$tarball holds no qrec-$version/packaging/deb/debian/control: it isn't Qrec $version's vendored source (a new file is in it only once git add has it)"
	fi

	key=$({ printf '%s\n%s\n' "$UBUNTU_IMAGE" "$BUILDER_PACKAGES"; sed -n '1,/^$/p' "$work/builder/debian/control"; } \
		| sha256sum | cut -c1-12)
	builder=qrec-deb-builder:$key
	if [ "$mode" = builder ] || ! docker image inspect "$builder" >/dev/null 2>&1; then
		log "Making the builder image $builder"
		docker rm -f qrec-deb-prepare >/dev/null 2>&1 || :
		# nice inside the container: the CLI's nice wouldn't reach it.
		docker run --init --name qrec-deb-prepare --cpus="$JOBS" --cpu-shares=256 --memory=12g \
			-v "$here/build.sh:/opt/qrec-deb-build.sh:ro" -v "$work/builder/debian:/opt/qrec-deb/debian:ro" \
			"$UBUNTU_IMAGE" nice -n 19 sh /opt/qrec-deb-build.sh --prepare-builder
		docker commit --change 'CMD ["/bin/bash"]' qrec-deb-prepare "$builder" >/dev/null
		docker rm qrec-deb-prepare >/dev/null
		[ "$mode" != builder ] || { log "$builder in $(duration $(($(date +%s) - began)))"; exit 0; }
	fi

	log "Building the .deb of Qrec $upstream in $builder, with no network"
	docker run --rm --init --name "qrec-deb-build-$$" --network none --cpus="$JOBS" --cpu-shares=256 --memory=12g \
		-v "$tarball:/opt/qrec-source.tar.xz:ro" -v "$work/out:/out" -v "$here/build.sh:/opt/qrec-deb-build.sh:ro" \
		-e JOBS="$JOBS" -e QREC_VERSION="$version" -e QREC_UPSTREAM="$upstream" -e QREC_DATE="$date" \
		-e QREC_SOURCE="$(basename "$tarball")" -e QREC_BUILDER="$builder" -e DEB_BUILD_OPTIONS="${DEB_BUILD_OPTIONS:-}" \
		-e HOST_UID="$(id -u)" -e HOST_GID="$(id -g)" \
		"$builder" nice -n 19 sh /opt/qrec-deb-build.sh --build \
		|| die "the build failed after $(duration $(($(date +%s) - began))) (its log is above)"
	log "Done in $(duration $(($(date +%s) - began))): $work/out"
}

case ${1:-} in
	--prepare-builder) prepare_builder ;;
	--build)
		trap 'chown -R "$HOST_UID:$HOST_GID" /out' EXIT
		build_deb
		;;
	*) host "$@" ;;
esac
