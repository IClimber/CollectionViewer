#!/bin/sh
# Додає CollectionViewer у меню програм. Сама програма лишається в цій теці: якщо теку
# перенести, скрипт треба запустити ще раз. Прибрати з меню: ./install.sh --remove
set -eu

id=io.github.iclimber.CollectionViewer
here=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
data=${XDG_DATA_HOME:-$HOME/.local/share}
entry=$data/applications/$id.desktop
icon=$data/icons/hicolor/scalable/apps/$id.svg

if [ "${1-}" = --remove ]; then
    rm -f "$entry" "$icon"
    exit
fi

install -Dm644 "$here/icon.svg" "$icon"
# За часом зміни цієї теки відкриті програми дізнаються, що значків побільшало.
touch "$data/icons/hicolor"

# Лапки, зворотні скісні й решту екрановано за Desktop Entry Specification: спершу для аргументу
# в лапках, потім для рядка у файлі.
program=$(printf '%s' "$here/collection-viewer" |
    sed -e 's/["`$\\]/\\&/g' -e 's/\\/\\\\/g' -e 's/%/%%/g')
mkdir -p "${entry%/*}"
cat >"$entry" <<END
[Desktop Entry]
Type=Application
Name=CollectionViewer
GenericName=File Manager
Comment=Browse files and collections of photos and videos
Exec="$program" %f
Icon=$id
StartupWMClass=collection-viewer
StartupNotify=true
Categories=System;FileTools;FileManager;
Keywords=folder;files;photos;videos;tags;faces;duplicates;
END
