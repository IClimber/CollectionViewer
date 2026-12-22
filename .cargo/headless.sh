#!/bin/sh
# Запускає програму з вікнами на окремому Xvfb, а не на екрані користувача.
#
# Самого xvfb-run замало: він підміняє лише DISPLAY, а в сесії Wayland GTK бере
# WAYLAND_DISPLAY і відкриває вікна на справжньому екрані.
#
# GSK_RENDERER=cairo: інакше GTK малює через Vulkan справжньою відеокартою, на якій
# працює екран користувача.
#
# Без шини сеансу й без установлених програм: інакше файл, який відкриває тест, система
# показала б на екрані користувача — своїм вікном «Open With» чи в уже запущеній програмі.
#
# Межа часу стоїть усередині: якщо обірвати сам xvfb-run, його Xvfb лишається жити.
data="$(cd "$(dirname "$0")/.." && pwd)/target/headless-data"
mkdir -p "$data/system" "$data/home"
for shared in fonts icons mime themes; do
    ln -sfn "/usr/share/$shared" "$data/system/$shared"
done
exec env -u WAYLAND_DISPLAY -u DISPLAY GDK_BACKEND=x11 GSK_RENDERER=cairo CV_HEADLESS=1 \
    DBUS_SESSION_BUS_ADDRESS=disabled: XDG_DATA_DIRS="$data/system" XDG_DATA_HOME="$data/home" \
    xvfb-run -a -s "-screen 0 1920x1080x24" timeout "${CV_TIMEOUT:-300}" "$@"
