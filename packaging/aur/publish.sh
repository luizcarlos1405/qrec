#!/bin/sh
# Publishes Qrec's AUR packages (packaging/aur/README.md, "Publishing"). The
# maintainer runs it by hand on their own machine, where git's ssh has their
# AUR key: it never runs in CI, never handles a key, and pushes nothing that
# they haven't confirmed by typing it.
#
#   packaging/aur/publish.sh [--dry-run] [--tarball FILE] PACKAGE...
#
# PACKAGE is qrec or qrec-git. Each is published on its own, in the order
# given: one that fails doesn't stop the next, and the script then exits 1.
# The PKGBUILDs are HEAD's, with no tracked file changed, and HEAD must be
# on GitHub's main with the same packaging/aur/: the AUR's copies are made of
# what the repository has. For each package it:
#
#   1. renders the AUR's copy of packaging/aur/<package>/PKGBUILD in
#      $QREC_AUR_DIR/publish/<package>/files/ (QREC_AUR_DIR: <repo>/tmp/aur):
#        qrec      the release's vendored tarball and its .sha256, from the
#                  v<pkgver> release on GitHub (or FILE, --tarball, with the
#                  release's .sha256), must agree, and the tarball's first
#                  header must name the tag's commit (source-tarball.sh
#                  writes it); its sha256 takes the place of the one SKIP;
#        qrec-git  its pkgver is git describe's of HEAD, as pkgver() makes it;
#   2. clones the package's AUR repository, ssh://aur@aur.archlinux.org/
#      <package>.git, with your ssh setup, into a temporary folder there,
#      and takes the pkgrel from its .SRCINFO: 1 for a new pkgver, the
#      AUR's + 1 when the recipe changed at the same pkgver. The recipe is
#      the PKGBUILD but its pkgver and pkgrel lines, and LICENSE: when the
#      AUR has it already, there is nothing to push, and it stops there, so
#      it is safe to run again. qrec-git's pkgver alone is no reason to push
#      (makepkg builds main's tip whatever the AUR's pkgver says);
#   3. runs packaging/aur/test.sh --from on exactly those files: makepkg and
#      namcap in archlinux:latest, the package installed and tried in a
#      fresh container (about 10 minutes at 3 CPUs). Its build container
#      writes the .SRCINFO, makepkg --printsrcinfo's, that goes with them;
#   4. commits PKGBUILD, .SRCINFO and LICENSE (this folder's, 0BSD) to the
#      clone, as its only files, with your git identity, shows the commit,
#      and pushes it to the AUR's master once you type
#      "push <package> <pkgver>-<pkgrel>" on the terminal.
#
# --dry-run does all of it but the push, and reads the AUR anonymously over
# https instead (https://aur.archlinux.org/<package>.git): without it, it
# stops, saying so. With --dry-run, --tarball takes FILE and FILE.sha256 as
# they are, from source-tarball.sh say, and the checks that need a release
# (its tag, GitHub's main) only say what a real run would refuse.
# QREC_AUR_REMOTE replaces the AUR's base URL (a file:// one tries the
# pkgrel rules on local bare repositories), and JOBS caps the test's CPUs.
set -eu

KNOWN_PACKAGES="qrec qrec-git"
# The AUR's ssh host keys' fingerprints, as https://aur.archlinux.org lists
# them (Ed25519, ECDSA, RSA): your known_hosts must have the AUR's key, and
# no other, before a real run clones.
AUR_HOST=aur.archlinux.org
AUR_FINGERPRINTS="SHA256:RFzBCUItH9LZS0cKB5UE6ceAYhBD5C8GeOBip8Z11+4
SHA256:uTa/0PndEgPZTf76e1DFqXKJEXKsn7m9ivhLQtzGOCI
SHA256:5s5cIyReIfNNVGRFdDbe3hdYiI5OelHGpw2rOUud3Q8"

log() { printf '\033[1;34m==> %s\033[0m\n' "$*" >&2; }
note() { printf '    %s\n' "$*" >&2; }
fail() { printf '\033[1;31mpublish.sh: %s\033[0m\n' "$*" >&2; exit 1; }
usage() { echo "usage: packaging/aur/publish.sh [--dry-run] [--tarball FILE] PACKAGE..." >&2; exit 2; }

# release_check MESSAGE: a check that a release (or GitHub's main) passes
# failed. A real run stops; a dry run says what a real run would do, and
# goes on.
release_check() {
	if [ "$dry_run" = yes ]; then
		note "Dry run, so on: $*. A real run would stop here."
	else
		fail "$*"
	fi
}

# same A B: whether files A and B have the same bytes.
same() { [ "$(sha256sum < "$1")" = "$(sha256sum < "$2")" ]; }

# set_line NAME VALUE: the one NAME= line of the rendered PKGBUILD says
# NAME=VALUE.
set_line() {
	[ "$(grep -c "^$1=" "$files/PKGBUILD")" = 1 ] || fail "the PKGBUILD has no one $1= line"
	sed "s/^$1=.*/$1=$2/" "$files/PKGBUILD" > "$files/PKGBUILD.new"
	mv "$files/PKGBUILD.new" "$files/PKGBUILD"
}

# recipe PKGBUILD: the PKGBUILD but its pkgver and pkgrel lines.
recipe() { sed -e '/^pkgver=/d' -e '/^pkgrel=/d' "$1"; }

# srcinfo_has LINE...: the .SRCINFO test.sh wrote has each LINE (with the
# tab makepkg puts before a package's fields, or without, as pkgbase).
srcinfo_has() {
	for line do
		grep -qxF -e "$line" -e "$(printf '\t%s' "$line")" "$files/.SRCINFO" \
			|| fail "the .SRCINFO test.sh wrote has no '$line': $files/.SRCINFO"
	done
}

# ask PHRASE: whether you typed PHRASE on the terminal.
ask() {
	if ! (: < /dev/tty) 2> /dev/null; then
		note "There is no terminal to type the confirmation on, so nothing is pushed."
		return 1
	fi
	printf '\nTo push it, type: %s\n> ' "$1" > /dev/tty
	answer=
	read -r answer < /dev/tty || return 1
	[ "$answer" = "$1" ]
}

# --- qrec: the release's tarball ----------------------------------------------

# fetch URL FILE: URL, a release's asset, into FILE.
fetch() {
	command -v curl > /dev/null || fail "curl is needed to download the release's assets"
	if ! timeout 960 curl -fsSL --retry 3 --connect-timeout 20 --max-time 900 -o "$2" "$1"; then
		fail "can't download $1: the release v$ver isn't published, or has no ${1##*/} (packages.yml's release job attaches it); a dry run can try a tarball of your own with --tarball"
	fi
}

render_qrec() {
	pkgbuild=$here/qrec/PKGBUILD
	ver=$(sed -n 's/^pkgver=//p' "$pkgbuild")
	version=$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version *= *"\([^"]*\)".*/\1/p' "$repo/Cargo.toml")
	{ [ -n "$ver" ] && [ "$ver" = "$version" ]; } \
		|| fail "packaging/aur/qrec/PKGBUILD says pkgver=$ver, Cargo.toml $version: a release commit sets both"
	[ "$(grep -o "'SKIP'" "$pkgbuild" | wc -l)" = 1 ] \
		|| fail "packaging/aur/qrec/PKGBUILD must have one 'SKIP', the tarball's sum"
	command -v xz > /dev/null || fail "xz is needed to read the tarball's commit (the dev shell has it)"
	name=qrec-$ver-vendored.tar.xz
	url=$github/releases/download/v$ver/$name
	download=$pub/download
	mkdir -p "$download"

	tag_commit=$(git -C "$repo" rev-parse --verify --quiet "refs/tags/v$ver^{commit}") || tag_commit=
	[ -n "$tag_commit" ] || release_check "there is no tag v$ver here (git fetch --tags): qrec builds a release"
	if [ -n "$tarball" ]; then
		[ -f "$tarball" ] || fail "there is no tarball at $tarball"
		[ "${tarball##*/}" = "$name" ] || fail "$tarball isn't $name, Qrec $ver's vendored source tarball"
		cp "$tarball" "$download/$name"
		if [ "$dry_run" = yes ]; then
			[ -f "$tarball.sha256" ] || fail "there is no $tarball.sha256 (source-tarball.sh writes one next to it)"
			cp "$tarball.sha256" "$download/$name.sha256"
			note "$name and its .sha256: $tarball"
		else
			# The AUR's sum is the release's: FILE must be its asset.
			fetch "$url.sha256" "$download/$name.sha256"
			note "$name: $tarball; its .sha256: $url.sha256"
		fi
	else
		log "Downloading $url and its .sha256"
		fetch "$url.sha256" "$download/$name.sha256"
		fetch "$url" "$download/$name"
	fi

	# The .sha256 names this tarball, once, and holds its sum.
	sums=$(wc -l < "$download/$name.sha256")
	read -r sum file < "$download/$name.sha256" || :
	case $sum in
	*[!0-9a-f]* | '') sum= ;;
	esac
	{ [ "$sums" = 1 ] && [ "${#sum}" = 64 ] && [ "${file#\*}" = "$name" ]; } \
		|| fail "$name.sha256 isn't one sha256 of $name: $(cat "$download/$name.sha256")"
	[ "$(sha256sum < "$download/$name" | cut -d' ' -f1)" = "$sum" ] \
		|| fail "$name doesn't match its .sha256: it isn't the release's"
	made=$(xz -dc "$download/$name" | git get-tar-commit-id) || made=
	[ -n "$made" ] || fail "$name names no commit in its first header, as source-tarball.sh's tarballs do"
	if [ -n "$tag_commit" ] && [ "$made" != "$tag_commit" ]; then
		release_check "$name is commit $made's, not the tag v$ver's ($tag_commit)"
	fi
	note "$name: sha256 $sum, commit $made"
	sed "s/'SKIP'/'$sum'/" "$pkgbuild" > "$files/PKGBUILD"
}

# After the pkgrel: the tarball next to the PKGBUILD, under the name its
# source gives it, where makepkg finds it.
place_qrec() {
	cp "$download/$name" "$files/qrec-$ver-$pkgrel-vendored.tar.xz"
}

# What test.sh's .SRCINFO must say of qrec's sources: the URL this
# downloaded the tarball from, and its sum.
srcinfo_qrec() {
	srcinfo_has "source = qrec-$ver-$pkgrel-vendored.tar.xz::$url" "sha256sums = $sum"
}

# --- qrec-git: main -----------------------------------------------------------

render_qrec_git() {
	describe=$(git -C "$repo" describe --long --abbrev=7 HEAD 2> /dev/null) \
		|| fail "git describe finds no release tag before HEAD, and qrec-git's pkgver() needs one: git fetch --tags"
	# As pkgver() makes it (package_data checks that this is its sed).
	ver=$(printf '%s\n' "$describe" | sed 's/^v//;s/\([^-]*-g\)/r\1/;s/-/./g')
	cp "$here/qrec-git/PKGBUILD" "$files/PKGBUILD"
	set_line pkgver "$ver"
	note "HEAD is $describe: pkgver $ver"
}

place_qrec_git() { :; }

srcinfo_qrec_git() {
	srcinfo_has "source = qrec::git+$github.git"
}

# --- Each package -------------------------------------------------------------

# aur_clone: the package's AUR repository in a temporary folder ($clone),
# and the version its .SRCINFO says ($aur_ver and $aur_rel, empty when the
# AUR has no such package yet).
aur_clone() {
	remote=$base/$package.git
	clone=$(mktemp -d "$pub/aur.XXXXXX")
	log "Cloning $remote"
	# timeout --foreground, here and for the push: git's ssh stays in the
	# terminal's foreground process group, where it can ask for your key's
	# passphrase. Plain timeout moves it out: the prompt then stops ssh,
	# and what you type is echoed and left for your shell. At the timeout
	# only git is killed, and an ssh still waiting for the passphrase may
	# take what you type next before it ends.
	if ! GIT_TERMINAL_PROMPT=0 timeout --foreground 300 git -c init.defaultBranch=master clone -q "$remote" "$clone" \
		2> "$pub/clone.txt"; then
		sed 's/^/    /' "$pub/clone.txt" >&2
		if [ "$dry_run" = yes ]; then
			fail "can't read the AUR's $package anonymously ($remote): the dry run needs its .SRCINFO to tell the pkgrel and what would change, so it stops here, having pushed nothing"
		fi
		fail "can't clone $remote with your ssh setup (packaging/aur/README.md, Publishing, says how to make it once); nothing was pushed"
	fi
	aur_ver=
	aur_rel=
	if ! git -C "$clone" rev-parse --verify --quiet HEAD > /dev/null; then
		note "The AUR has no $package yet: the first push makes it, with the pushing account as its maintainer."
		return
	fi
	[ -f "$clone/.SRCINFO" ] || fail "the AUR's $package has no .SRCINFO"
	aur_ver=$(sed -n 's/^\tpkgver = //p' "$clone/.SRCINFO" | head -n 1)
	aur_rel=$(sed -n 's/^\tpkgrel = //p' "$clone/.SRCINFO" | head -n 1)
	case $aur_rel in
	'' | *[!0-9]*) fail "the AUR's $package says pkgrel '$aur_rel', which isn't a whole number" ;;
	esac
	[ -n "$aur_ver" ] || fail "the AUR's $package's .SRCINFO has no pkgver"
	note "The AUR has $package $aur_ver-$aur_rel (its commit $(git -C "$clone" rev-parse --short HEAD))."
}

# decide_pkgrel: $pkgrel, or no push at all.
decide_pkgrel() {
	pkgrel=1
	if [ -z "$aur_ver" ]; then
		why="a new package"
		return
	fi
	if [ "$aur_ver" != "$ver" ] \
		&& [ "$(printf '%s\n%s\n' "$aur_ver" "$ver" | sort -V | tail -n 1)" != "$ver" ]; then
		fail "the AUR has $package $aur_ver-$aur_rel, newer than HEAD's $ver: publish from main's tip"
	fi
	recipe "$files/PKGBUILD" > "$pub/recipe"
	if [ -f "$clone/PKGBUILD" ]; then recipe "$clone/PKGBUILD"; fi > "$pub/aur-recipe"
	if same "$pub/recipe" "$pub/aur-recipe" && [ -f "$clone/LICENSE" ] && same "$clone/LICENSE" "$here/LICENSE"; then
		if [ "$aur_ver" = "$ver" ]; then
			log "$package $aur_ver-$aur_rel is on the AUR with this recipe: nothing to push"
			exit 0
		fi
		if [ "$package" = qrec-git ]; then
			log "The AUR's qrec-git ($aur_ver-$aur_rel) has this recipe: nothing to push. A new commit alone is no reason to, as makepkg builds main's tip whatever the AUR's pkgver says."
			exit 0
		fi
	fi
	if [ "$aur_ver" = "$ver" ]; then
		pkgrel=$((aur_rel + 1))
		why="the recipe changed at the AUR's pkgver ($aur_ver-$aur_rel)"
	elif [ "$package" = qrec-git ]; then
		why="the recipe changed (the AUR has $aur_ver-$aur_rel)"
	else
		why="a new pkgver (the AUR has $aur_ver-$aur_rel)"
	fi
}

publish() {
	package=$1
	pub=$work/publish/$package
	files=$pub/files
	trap 'rm -rf "${clone:-}"' EXIT
	trap 'exit 130' HUP INT TERM
	rm -rf "$pub"
	mkdir -p "$files"
	log "$package"
	kind=$(printf '%s' "$package" | tr - _)
	"render_$kind"
	aur_clone
	decide_pkgrel
	set_line pkgrel "$pkgrel"
	"place_$kind"
	log "$package $ver-$pkgrel: $why"

	log "Testing exactly these files: packaging/aur/test.sh --from $files $package"
	if ! QREC_AUR_DIR=$work sh "$here/test.sh" --from "$files" "$package"; then
		fail "test.sh failed on the files publish.sh would push ($work/$package/out/summary.txt): nothing was pushed"
	fi
	out=$work/$package/out
	[ -s "$out/.SRCINFO" ] || fail "test.sh wrote no .SRCINFO in $out"
	cp "$out/.SRCINFO" "$files/.SRCINFO"
	srcinfo_has "pkgbase = $package" "pkgver = $ver" "pkgrel = $pkgrel"
	"srcinfo_$kind"
	built=$(cat "$out/package")
	[ "$built" = "$package-$ver-$pkgrel-x86_64.pkg.tar.zst" ] \
		|| fail "test.sh built $built, not $package $ver-$pkgrel"

	# The clone holds these three files and no other.
	git -C "$clone" rm -r -q --ignore-unmatch -- .
	cp "$files/PKGBUILD" "$files/.SRCINFO" "$here/LICENSE" "$clone/"
	git -C "$clone" add -A
	if git -C "$clone" diff --cached --quiet; then
		log "$package $ver-$pkgrel: the AUR has these files already, nothing to push"
		exit 0
	fi
	if [ -n "$aur_ver" ]; then verb=upgpkg; else verb=addpkg; fi
	git -C "$clone" commit -q --no-verify -m "$verb: $package $ver-$pkgrel" \
		-m "packaging/aur/$package of $github at $head, by packaging/aur/publish.sh." \
		|| fail "git commit failed in $clone (is your git user.name and user.email set?)"
	log "The commit for $remote, branch master:"
	git -C "$clone" --no-pager show --stat --patch --format=fuller HEAD

	if [ "$dry_run" = yes ]; then
		log "Dry run: $package $ver-$pkgrel would be pushed as above; nothing was pushed"
		exit 0
	fi
	phrase="push $package $ver-$pkgrel"
	ask "$phrase" || fail "you didn't type '$phrase': nothing was pushed"
	log "Pushing to $remote"
	timeout --foreground 300 git -C "$clone" push --no-verify origin HEAD:refs/heads/master \
		|| fail "the push failed (above): run publish.sh again once that is fixed"
	log "$package $ver-$pkgrel is on the AUR: https://aur.archlinux.org/packages/$package"
}

# --- Before any package ---------------------------------------------------------

# The AUR's host key must be in your known_hosts, as the AUR lists it, before
# ssh connects: a first connection would ask you about an unknown key, and a
# key you trusted that isn't the AUR's stops here.
check_host_key() {
	for tool in ssh ssh-keygen; do
		command -v "$tool" > /dev/null || fail "$tool is needed"
	done
	known=
	for hosts in $(ssh -G "$AUR_HOST" 2> /dev/null \
		| sed -n -e 's/^userknownhostsfile //p' -e 's/^globalknownhostsfile //p'); do
		[ -f "$hosts" ] || continue
		known="$known$(ssh-keygen -l -F "$AUR_HOST" -f "$hosts" 2> /dev/null | sed -n '/^#/!s/^[^ ]* [^ ]* \([^ ]*\).*/\1/p')
"
	done
	known=$(printf '%s' "$known" | sed '/^$/d')
	[ -n "$known" ] \
		|| fail "ssh doesn't know $AUR_HOST's host key yet: packaging/aur/README.md, Publishing, says how to check it once"
	for fingerprint in $known; do
		printf '%s\n' "$AUR_FINGERPRINTS" | grep -qxF "$fingerprint" \
			|| fail "your known_hosts has a key for $AUR_HOST, $fingerprint, that isn't one the AUR lists (https://aur.archlinux.org): remove it, and check the AUR's again"
	done
	note "known_hosts has $AUR_HOST's key, as the AUR lists it."
}

# HEAD is on GitHub's main, and main's tip has HEAD's packaging/aur/.
# --foreground as for the AUR: your git config may send GitHub's URLs
# through ssh.
check_main() {
	tip=$(GIT_TERMINAL_PROMPT=0 timeout --foreground 120 git ls-remote "$github.git" refs/heads/main 2> /dev/null | cut -f1) \
		|| tip=
	if [ -z "$tip" ]; then
		release_check "can't read GitHub's main ($github.git)"
	elif ! git -C "$repo" cat-file -e "$tip^{commit}" 2> /dev/null; then
		release_check "GitHub's main is at $tip, which this checkout doesn't have: git pull, then publish from main's tip"
	elif ! git -C "$repo" merge-base --is-ancestor "$head" "$tip"; then
		release_check "HEAD ($head) isn't on GitHub's main ($tip): the AUR's copies are made of the repository's, so push it first"
	elif ! git -C "$repo" diff --quiet "$head" "$tip" -- packaging/aur; then
		release_check "GitHub's main ($tip) has other packaging/aur/ files than HEAD: publish from main's tip"
	else
		note "HEAD is on GitHub's main ($tip)."
	fi
}

if [ -n "${CI+set}" ] || [ -n "${GITHUB_ACTIONS+set}" ]; then
	fail "CI or GITHUB_ACTIONS is set: publish.sh is run by hand by the maintainer, never in CI (aur.yml only tests). Unset them if this is your own terminal."
fi
dry_run=no
tarball=
while [ $# -gt 0 ]; do
	case $1 in
	--dry-run) dry_run=yes ;;
	--tarball)
		[ $# -ge 2 ] || usage
		tarball=$2
		shift
		;;
	--tarball=*) tarball=${1#--tarball=} ;;
	-h | --help)
		sed -n '2,/^set -eu$/{/^set -eu$/d;s/^# \{0,1\}//;p;}' "$0"
		exit 0
		;;
	-*) usage ;;
	*) break ;;
	esac
	shift
done
[ $# -gt 0 ] || usage
for package do
	case " $KNOWN_PACKAGES " in
	*" $package "*) ;;
	*) fail "there is no package $package: publish.sh publishes $KNOWN_PACKAGES" ;;
	esac
done
if [ -n "$tarball" ]; then
	case " $* " in
	*" qrec "*) ;;
	*) fail "--tarball is qrec's: give qrec too" ;;
	esac
	folder=$(cd "$(dirname "$tarball")" 2> /dev/null && pwd) || fail "there is no folder $(dirname "$tarball")"
	tarball=$folder/$(basename "$tarball")
fi

for tool in git docker sed sha256sum timeout sort; do
	command -v "$tool" > /dev/null || fail "$tool is needed"
done
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
work=${QREC_AUR_DIR:-$repo/tmp/aur}
mkdir -p "$work/publish"
work=$(cd "$work" && pwd)
top=$(git -C "$repo" rev-parse --show-toplevel 2> /dev/null) || top=
{ [ -n "$top" ] && [ "$(cd "$top" && pwd -P)" = "$(cd "$repo" && pwd -P)" ]; } \
	|| fail "$repo isn't a git checkout"
[ -z "$(git -C "$repo" status --porcelain --untracked-files=no)" ] \
	|| fail "tracked files changed since HEAD: commit or stash them, as publish.sh publishes HEAD's PKGBUILDs"
head=$(git -C "$repo" rev-parse HEAD)
# The repository the PKGBUILDs name (their url=, the same in both).
github=$(sed -n "s/^url='\(https:\/\/github\.com\/[^']*\)'\$/\1/p" "$here/qrec/PKGBUILD")
[ -n "$github" ] || fail "packaging/aur/qrec/PKGBUILD's url= isn't a GitHub repository's"

if [ "$dry_run" = yes ]; then
	log "Dry run: everything but the push, the AUR read anonymously"
	base=${QREC_AUR_REMOTE:-https://$AUR_HOST}
else
	base=${QREC_AUR_REMOTE:-ssh://aur@$AUR_HOST}
	case $base in
	ssh://*"@$AUR_HOST" | ssh://"$AUR_HOST") check_host_key ;;
	esac
fi
[ -z "${QREC_AUR_REMOTE:-}" ] || note "The AUR's base URL is QREC_AUR_REMOTE's: $base"
log "HEAD $head, $(git -C "$repo" log -1 --format=%s HEAD)"
check_main

# Ctrl-C stops every package, not just this one (each runs in a shell of its
# own, which ends first).
trap 'printf "\npublish.sh: stopped\n" >&2; exit 130' HUP INT TERM
failed=
for package do
	set +e
	(
		set -e
		publish "$package"
	)
	status=$?
	set -e
	[ "$status" = 0 ] || failed="$failed $package"
done
if [ -n "$failed" ]; then
	[ "$dry_run" = no ] || fail "the dry run failed for:$failed (the messages above say why)"
	fail "not published:$failed (the messages above say why)"
fi
if [ "$dry_run" = yes ]; then
	log "Dry run done: $*"
else
	log "Done: $*"
fi
