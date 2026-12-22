#!/bin/sh
# Запускає програму з вікнами на окремому Xvfb, а не на екрані користувача.
#
# Самого xvfb-run замало: він підміняє лише DISPLAY, а в сесії Wayland GTK бере
# WAYLAND_DISPLAY і відкриває вікна на справжньому екрані.
#
# GSK_RENDERER=cairo: інакше GTK малює через Vulkan справжньою відеокартою, на якій
# працює екран користувача.
#
# Межа часу стоїть усередині: якщо обірвати сам xvfb-run, його Xvfb лишається жити.
exec env -u WAYLAND_DISPLAY -u DISPLAY GDK_BACKEND=x11 GSK_RENDERER=cairo CV_HEADLESS=1 \
    xvfb-run -a -s "-screen 0 1920x1080x24" timeout "${CV_TIMEOUT:-300}" "$@"
