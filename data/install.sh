#!/bin/sh
# Installs what Qrec needs besides its binary under a prefix: the desktop
# entry, AppStream metadata, icons, the GUI's fonts and the licenses
# (docs/GUI.md G§6.4):
#
#   share/applications/com.rsensato.qrec.desktop
#   share/metainfo/com.rsensato.qrec.metainfo.xml
#   share/icons/hicolor/scalable/apps/com.rsensato.qrec.svg
#   share/icons/hicolor/{16x16,32x32,48x48,64x64,128x128,256x256,512x512}/apps/com.rsensato.qrec.png
#   share/icons/hicolor/symbolic/apps/com.rsensato.qrec-symbolic.svg
#   share/qrec/fonts/Fraunces[SOFT,WONK,opsz,wght].ttf
#   share/qrec/fonts/AtkinsonHyperlegibleNext[wght].ttf
#   share/qrec/fonts/JetBrainsMono[wght].ttf
#   share/licenses/qrec/LICENSE (Qrec's, GPL-3.0-or-later)
#   share/licenses/qrec/LICENSE-lucide.txt (the icons', ISC and MIT)
#   share/licenses/qrec-fonts/OFL-{Fraunces,AtkinsonHyperlegibleNext,JetBrainsMono}.txt
#
# The file and icon names are the app id (SPEC's App ID row; the window's
# Wayland app_id, so the compositor finds the entry).
#
# The app icon is the pen file's (`ptPs6`, design/qrec.pen): the scalable
# SVG and the hicolor PNGs in data/icons/ are written by
# crates/qrec-gui/tests/art.rs from the 2026-10-17 export (the PNGs are the
# pen's own renders: rsvg's differ visibly at the small sizes). The symbolic
# icon is the REC glyph, the app icon's symbolic form (DESIGN.md). The
# GUI's symbolic icons are Lucide's: their license goes with the package.
#
# The fonts are the GUI's (crates/qrec-gui/src/theme/fonts.rs, SPEC §15.3):
# upstream's variable fonts, kept in data/fonts with their sha256s
# (data/fonts/SHA256SUMS; THIRD-PARTY.md says where each comes from) and
# their OFL texts. The GUI looks for them next to its binary, in
# <exe>/../share/qrec/fonts, so the binary goes in <prefix>/bin (the caller
# installs it). No installed file names the prefix, so it may be a staging
# folder ($pkgdir/usr, debian/qrec/usr, /app). Their names hold brackets
# and commas: always quoted, never a glob.
#
# With a license folder name (Flatpak's app id: share/licenses/<app-id>;
# the AUR package's name, as Arch keeps a package's licenses), every
# license text goes in share/licenses/<name>/ instead of qrec/ and
# qrec-fonts/.
#
# Needs only sh and install. The Nix package runs it in postInstall
# (flake.nix), the AppImage's build in its container
# (packaging/appimage/build.sh), the AUR package's package()
# (packaging/aur/qrec/PKGBUILD), and the .deb's debian/rules
# (packaging/deb/debian), which then removes share/licenses: Debian keeps
# the license texts in the package's copyright file. `data/install.sh
# ~/.local` installs it for one person, with the binary in ~/.local/bin.
#
# Usage: data/install.sh <prefix> [<license folder name>]
set -eu

usage="usage: data/install.sh <prefix> [<license folder name>]"
[ $# -ge 1 ] && [ $# -le 2 ] && [ -n "$1" ] || { echo "$usage" >&2; exit 2; }
prefix=$1
licenses=$prefix/share/licenses/qrec
font_licenses=$prefix/share/licenses/qrec-fonts
if [ $# = 2 ]; then
  case $2 in
    '' | . | .. | */*) echo "install.sh: not a folder name: '$2'" >&2; exit 2 ;;
  esac
  licenses=$prefix/share/licenses/$2
  font_licenses=$licenses
fi
here=$(cd "$(dirname "$0")" && pwd)
root=$(dirname "$here")
id=com.rsensato.qrec
art=$here/icons/hicolor
glyph=$root/crates/qrec-gui/resources/icons/scalable/actions/qrec-record-symbolic.svg
license=$root/crates/qrec-gui/resources/icons/LICENSE-lucide.txt
metainfo=$here/$id.metainfo.xml
fonts=$here/fonts
sizes="16 32 48 64 128 256 512"
families="Fraunces AtkinsonHyperlegibleNext JetBrainsMono"
icons=$prefix/share/icons/hicolor

for file in "$here/$id.desktop" "$metainfo" "$art/scalable/apps/$id.svg" "$glyph" "$license" "$root/LICENSE" \
  "$fonts/Fraunces[SOFT,WONK,opsz,wght].ttf" "$fonts/AtkinsonHyperlegibleNext[wght].ttf" "$fonts/JetBrainsMono[wght].ttf"; do
  [ -f "$file" ] || { echo "install.sh: missing $file" >&2; exit 1; }
done
for size in $sizes; do
  png=$art/${size}x${size}/apps/$id.png
  [ -f "$png" ] || { echo "install.sh: missing $png" >&2; exit 1; }
done
for family in $families; do
  [ -f "$fonts/OFL-$family.txt" ] || { echo "install.sh: missing $fonts/OFL-$family.txt" >&2; exit 1; }
done

install -D -m 644 "$here/$id.desktop" "$prefix/share/applications/$id.desktop"
install -D -m 644 "$metainfo" "$prefix/share/metainfo/$id.metainfo.xml"
install -D -m 644 "$art/scalable/apps/$id.svg" "$icons/scalable/apps/$id.svg"
for size in $sizes; do
  install -D -m 644 "$art/${size}x${size}/apps/$id.png" "$icons/${size}x${size}/apps/$id.png"
done
install -D -m 644 "$glyph" "$icons/symbolic/apps/$id-symbolic.svg"
for font in "Fraunces[SOFT,WONK,opsz,wght].ttf" "AtkinsonHyperlegibleNext[wght].ttf" "JetBrainsMono[wght].ttf"; do
  install -D -m 644 "$fonts/$font" "$prefix/share/qrec/fonts/$font"
done
install -D -m 644 "$root/LICENSE" "$licenses/LICENSE"
install -D -m 644 "$license" "$licenses/LICENSE-lucide.txt"
for family in $families; do
  install -D -m 644 "$fonts/OFL-$family.txt" "$font_licenses/OFL-$family.txt"
done
