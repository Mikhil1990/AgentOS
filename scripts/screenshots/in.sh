#!/bin/bash
# Inside the container: its own D-Bus, screen, home and runtime folder. Nothing of the host is used.
export HOME=/home/demo XDG_RUNTIME_DIR=/tmp/rt WLR_BACKENDS=x11 WLR_RENDERER=pixman DISPLAY=:9 USER=demo LIBGL_ALWAYS_SOFTWARE=1
mkdir -p -m700 $XDG_RUNTIME_DIR; mkdir -p $HOME/Documents $HOME/.local/share $HOME/.config/agentos
cat > $HOME/.config/agentos/config.yaml <<'Y'
server: /s/model.py
model: /s/model.py
port: 8099
folders: [~/Documents]
change_folders: [~/Documents]
Y
Xvfb :9 -screen 0 1200x1400x24 >/dev/null 2>&1 & sleep .5
printf 'output * resolution 1200x900\ndefault_border none\n' > /tmp/sway.cfg
eval "$(dbus-daemon --session --fork --print-address=1 | sed 's/^/export DBUS_SESSION_BUS_ADDRESS=/;s/,guid.*//')"
# A copy, because the program itself has rights that a container does not give.
cp /usr/bin/sway /tmp/sway; /tmp/sway -c /tmp/sway.cfg > /tmp/sway.log 2>&1 &
for i in $(seq 100); do S=$(ls $XDG_RUNTIME_DIR/sway-ipc* 2>/dev/null) && break; sleep .05; done
export SWAYSOCK=$S WAYLAND_DISPLAY=wayland-1; sleep .5
exec python3 -u -I /s/shoot.py "$@"
