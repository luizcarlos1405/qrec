#!/bin/sh
# Makes Qrec's source tarball with every crate it builds with, the one each
# release attaches (packaging/README.md):
#
#   packaging/source-tarball.sh [REV] [OUTDIR]
#
# REV is a revision of this repository, HEAD by default; uncommitted
# changes are never in it. A release tag, v<version>, must name a commit
# whose Cargo.toml says that version. OUTDIR, by default
# $QREC_SOURCE_DIR/out (QREC_SOURCE_DIR: <repo>/tmp/source), gets
#
#   qrec-<version>-vendored.tar.xz          its top folder: qrec-<version>/
#   qrec-<version>-vendored.tar.xz.sha256   its sha256, for sha256sum -c
#
# and the script prints the tarball's path. <version> is the workspace's,
# from REV's Cargo.toml. The tarball holds:
#
#   - REV's tracked files (git archive), but those in LEFT_OUT (below);
#   - vendor/: every crate Cargo.lock names, for every platform, as
#     `cargo vendor --locked --versioned-dirs` copies them;
#   - .cargo/config.toml, which points cargo at vendor/, so that in its
#     folder `cargo build --frozen --release` needs no network.
#
# Its first header names REV's commit, as git archive's tarballs do (a pax
# global header that `git get-tar-commit-id` prints and tar skips), so that
# the tarball itself says which commit it is.
#
# The same REV gives the same bytes with the same cargo, GNU tar and xz:
# names sorted, every file dated REV's commit time, owner and group 0, modes
# normalized, no atime or ctime, xz -6 on one thread. The dev shell's three
# are the flake's (nixpkgs, pinned by flake.lock), and CI takes them from
# there too:
#
#   nix shell --inputs-from . nixpkgs#cargo nixpkgs#gnutar nixpkgs#xz \
#     --command packaging/source-tarball.sh "$REV"
#
# So a release's tarball can be made again from its tag and checked against
# the release's .sha256. cargo vendor downloads into a CARGO_HOME of its
# own, $QREC_SOURCE_DIR/cargo-home (about 300 MB), where nothing is ever
# built: what it copies is what crates.io serves, whatever ~/.cargo holds.
#
# Before it writes the files, it unpacks the tarball and checks it: one top
# folder, none of LEFT_OUT nor target/, tmp/ or .git, and cargo resolves and
# fetches every crate offline there with an empty CARGO_HOME (cargo metadata
# and cargo fetch, --frozen). It compiles nothing.
set -eu

# What the tarball leaves out of REV's files: nothing builds, tests or
# installs Qrec from them, and they would be most of it.
#   design/          the design boards and their exports (52 MB). The tests
#                    that compare the theme tokens, the art and the icons
#                    with it skip themselves without it, as in the Nix
#                    package, whose source leaves it out too.
#   DESIGN-assets/   the sample images the boards show (1.1 MB).
#   .claude/ .agents/ .impeccable/
#                    the coding assistants' skills and notes for the design
#                    work (2.2 MB), most of it a third party's skill
#                    (impeccable, Apache-2.0).
LEFT_OUT="design DESIGN-assets .claude .agents .impeccable"

log() { printf '\033[1;34m==> %s\033[0m\n' "$*" >&2; }
note() { printf '    %s\n' "$*" >&2; }
die() { printf '\033[1;31msource-tarball.sh: %s\033[0m\n' "$*" >&2; exit 1; }

here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/.." && pwd)
dir=${QREC_SOURCE_DIR:-$repo/tmp/source}
rev=${1:-HEAD}
rev_given=${1:+yes}
outdir=${2:-$dir/out}

for tool in git cargo tar xz sha256sum timeout; do
	command -v "$tool" >/dev/null || die "$tool is needed (the dev shell has every tool this uses)"
done
tar --version | head -n 1 | grep -q 'GNU tar' || die "GNU tar is needed: --sort, --mtime and --mode make the tarball the same each time"
# Options of the user's that tar and xz would add to the ones below.
unset TAR_OPTIONS XZ_DEFAULTS XZ_OPT

# --- The revision and its version --------------------------------------------

commit=$(git -C "$repo" rev-parse --verify --quiet "$rev^{commit}") || die "$rev names no commit"
version=$(git -C "$repo" show "$commit:Cargo.toml" \
	| sed -n '/^\[workspace\.package\]/,/^\[/s/^version *= *"\([^"]*\)".*/\1/p')
case $version in
'' | *[!0-9A-Za-z.+-]*) die "$rev's Cargo.toml has no [workspace.package] version, or an odd one: '$version'" ;;
esac
tag=${rev#refs/tags/}
case $tag in
v[0-9]*)
	if git -C "$repo" show-ref --verify --quiet "refs/tags/$tag"; then
		[ "$tag" = "v$version" ] || die "tag $tag, but its Cargo.toml says $version"
	fi
	;;
esac
epoch=$(git -C "$repo" log -1 --format=%ct "$commit")
top=qrec-$version
name=$top-vendored.tar.xz

umask 022
mkdir -p "$dir" "$outdir"
outdir=$(cd "$outdir" && pwd)
work=$(mktemp -d "$dir/work.XXXXXX")
trap 'rm -rf "$work"' EXIT
trap 'exit 1' HUP INT TERM

log "Qrec $version: $rev, commit $commit"
if [ -z "$rev_given" ] && [ -n "$(git -C "$repo" status --porcelain --untracked-files=no)" ]; then
	note "The working tree has uncommitted changes, which aren't in it: it is HEAD's."
fi

# --- The tracked files ---------------------------------------------------------

set --
for path in $LEFT_OUT; do
	set -- "$@" ":(exclude)$path"
done
# Without the user's line-ending and attribute settings, which git archive
# would apply.
git -C "$repo" -c core.autocrlf=false -c core.attributesFile=/dev/null \
	archive --format=tar --prefix="$top/" -o "$work/git.tar" "$commit" -- . "$@"
tar -x -f "$work/git.tar" -C "$work"
rm "$work/git.tar"
[ ! -e "$work/$top/vendor" ] || die "$rev has a vendor/ of its own"
[ ! -e "$work/$top/.cargo/config.toml" ] || die "$rev has a .cargo/config.toml, which the vendored source would replace"

# --- Every crate ---------------------------------------------------------------

log "Vendoring the crates in Cargo.lock"
if ! (cd "$work/$top" && CARGO_HOME="$dir/cargo-home" timeout 900 \
	cargo vendor --locked --versioned-dirs vendor) > "$work/vendor.toml" 2> "$work/vendor.log"; then
	tail -n 20 "$work/vendor.log" >&2
	die "cargo vendor failed"
fi
if ! grep -qx 'replace-with = "vendored-sources"' "$work/vendor.toml" \
	|| ! grep -qx 'directory = "vendor"' "$work/vendor.toml"; then
	die "cargo vendor printed an unexpected configuration: $(cat "$work/vendor.toml")"
fi
mkdir -p "$work/$top/.cargo"
{
	echo "# Cargo builds from vendor/, every crate Cargo.lock names, so it needs no"
	echo "# network (packaging/source-tarball.sh wrote this file and vendor/)."
	echo
	cat "$work/vendor.toml"
} > "$work/$top/.cargo/config.toml"
crates=$(find "$work/$top/vendor" -mindepth 1 -maxdepth 1 -type d | wc -l)

# --- Pack ------------------------------------------------------------------------

log "Packing $crates crates and the source"
# The commit goes in a global header named and dated as git archive's
# (tar's own name for it holds its process id, and its date is the run's).
LC_ALL=C tar -C "$work" --sort=name --format=posix \
	--pax-option=exthdr.name=%d/PaxHeaders/%f,delete=atime,delete=ctime \
	--pax-option="globexthdr.name=pax_global_header,globexthdr.mtime=$epoch,comment=$commit" \
	--mtime="@$epoch" --owner=0 --group=0 --numeric-owner --mode=u+rw,go=rX \
	--no-acls --no-selinux --no-xattrs \
	-cf "$work/$top.tar" "$top"
rm -rf "${work:?}/$top"
[ "$(git get-tar-commit-id < "$work/$top.tar")" = "$commit" ] \
	|| die "tar didn't write the commit in the tarball's first header"
tar_sha256=$(sha256sum < "$work/$top.tar" | cut -d' ' -f1)
tar_bytes=$(wc -c < "$work/$top.tar")
xz --format=xz --check=crc64 -6 --threads=1 -c "$work/$top.tar" > "$work/$name"
rm "$work/$top.tar"

# --- Check it ------------------------------------------------------------------

log "Checking that it builds offline (cargo metadata and fetch, --frozen)"
mkdir "$work/check" "$work/check-home"
tar -x -J -f "$work/$name" -C "$work/check"
[ "$(ls -A "$work/check")" = "$top" ] || die "the tarball holds more than $top/: $(ls -A "$work/check")"
for path in $LEFT_OUT target tmp .git; do
	if [ -e "$work/check/$top/$path" ] || [ -L "$work/check/$top/$path" ]; then
		die "the tarball holds $path"
	fi
done
if ! (cd "$work/check/$top" && CARGO_HOME="$work/check-home" \
	timeout 300 cargo metadata --frozen --format-version 1 > /dev/null \
	&& CARGO_HOME="$work/check-home" timeout 300 cargo fetch --frozen) 2> "$work/check.log"; then
	tail -n 20 "$work/check.log" >&2
	die "cargo can't resolve the tarball's crates offline"
fi

# --- Out -------------------------------------------------------------------------

rm -f "$outdir/$name.sha256"
mv "$work/$name" "$outdir/$name.part"
mv -f "$outdir/$name.part" "$outdir/$name"
(cd "$outdir" && sha256sum "$name" > "$name.sha256")

log "$outdir/$name"
note "sha256 $(cut -d' ' -f1 "$outdir/$name.sha256"), $(wc -c < "$outdir/$name") bytes"
note "the tar: sha256 $tar_sha256, $tar_bytes bytes; $crates crates in vendor/"
note "files dated $(git -C "$repo" log -1 --format=%cI "$commit") (commit time, $epoch)"
note "made with $(cargo --version), $(tar --version | head -n 1), $(xz --version | head -n 1)"
printf '%s\n' "$outdir/$name"
