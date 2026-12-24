#!/usr/bin/env bash
# Intended only for the disposable Arch CI runner, running as root.
set -euo pipefail
dist=$1
version=$2
base="$dist/dk2b-buddy-$version-1-x86_64.pkg.tar.zst"
dota="$dist/dk2b-dota2-$version-1-x86_64.pkg.tar.zst"
raven="$dist/dk2b-ravenswatch-$version-1-x86_64.pkg.tar.zst"
shopt -s nullglob
packages=("$dist"/*.pkg.tar.zst)
[[ ${#packages[@]} == 3 ]]
for package in "$base" "$dota" "$raven"; do
    test -s "$package"
done
bsdtar -xOf "$base" .PKGINFO | grep -Fx 'pkgname = dk2b-buddy'
bsdtar -xOf "$dota" .PKGINFO | grep -Fx 'pkgname = dk2b-dota2'
bsdtar -xOf "$raven" .PKGINFO | grep -Fx 'pkgname = dk2b-ravenswatch'
for package in "$dota" "$raven"; do
    bsdtar -xOf "$package" .PKGINFO | grep -Fx "depend = dk2b-buddy=$version-1"
done

plugins() { runuser -u builder -- buddy --list-plugins; }
pacman -U --noconfirm "$base"
[[ $(plugins) == '' ]]
test -e /usr/share/buddy/plugins/.managed
test -s /usr/share/licenses/dk2b-buddy/CormorantSC-OFL.txt
test ! -e /usr/share/buddy/plugins/dota2
test ! -e /usr/share/buddy/plugins/ravenswatch
test ! -e /usr/bin/buddy-ravenswatch-deck
test ! -e /usr/bin/buddy-add-to-steam
test ! -e /usr/lib/dk2b/libdk2b_vulkan_layer.so
desktop-file-validate /usr/share/applications/cy.hexor.dk2b.desktop
appstreamcli validate --no-net /usr/share/metainfo/cy.hexor.dk2b.metainfo.xml
test -s /usr/share/icons/hicolor/scalable/apps/cy.hexor.dk2b.svg
test -s /usr/share/icons/hicolor/256x256/apps/cy.hexor.dk2b.png

pacman -U --noconfirm "$dota"
[[ $(plugins) == 'dota2' ]]
test -s /usr/lib/dk2b/libdk2b_vulkan_layer.so
test -L /usr/bin/dk2b
test ! -e /usr/share/buddy/plugins/ravenswatch
test ! -e /usr/bin/buddy-ravenswatch-deck
test ! -e /usr/bin/buddy-add-to-steam
pacman -R --noconfirm dk2b-dota2
[[ $(plugins) == '' ]]

pacman -U --noconfirm "$raven"
[[ $(plugins) == 'ravenswatch' ]]
test -x /usr/bin/buddy-ravenswatch-deck
test -x /usr/bin/buddy-add-to-steam
desktop-file-validate /usr/share/applications/cy.hexor.dk2b.ravenswatch-deck.desktop
desktop-file-validate /etc/xdg/autostart/cy.hexor.dk2b.ravenswatch-deck.desktop
python "$(dirname "$0")/test-steam-deck.py"
test ! -e /usr/share/buddy/plugins/dota2
test ! -e /usr/lib/dk2b/libdk2b_vulkan_layer.so
pacman -U --noconfirm "$dota"
[[ $(plugins) == $'dota2\nravenswatch' ]]

# Both selected for the downstream Vulkan smoke test. They remain independently
# removable; no game code is executed during these install checks.
