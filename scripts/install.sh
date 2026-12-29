#!/bin/bash
# Installs AgentOS for this user (no root): the service, the window, a menu entry and a shortcut.
# install.sh           build and install
# install.sh --remove  take it off again; settings and history stay
set -e
REPO=$(cd "$(dirname "$0")/.." && pwd)
BIN=$HOME/.local/bin
UNIT=$HOME/.config/systemd/user/agentos-agentd.service
BUS=$HOME/.local/share/dbus-1/services/org.agentos.Agent1.service
MENU=$HOME/.local/share/applications/org.agentos.Window.desktop
ICON=$HOME/.local/share/icons/hicolor/512x512/apps/org.agentos.Window.png
# The icon of earlier installs; GNOME would prefer it to the PNG.
OLD_ICON=$HOME/.local/share/icons/hicolor/scalable/apps/org.agentos.Window.svg
KEYS=org.gnome.settings-daemon.plugins.media-keys
SLOT=/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/agentos/
SHORTCUT=${AGENTOS_SHORTCUT:-<Super>j}

slots() { gsettings get $KEYS custom-keybindings | sed "s/^@as //"; }

if [ "$1" = --remove ]; then
  systemctl --user stop agentos-agentd 2>/dev/null || true
  rm -f "$UNIT" "$BUS" "$MENU" "$ICON" "$OLD_ICON" "$BIN/agentos" "$BIN/agentos-agentd" "$BIN/agentos-question" ~/.local/share/agentos/{agent-browser,himalaya,calendula,google-token}
  gsettings set $KEYS custom-keybindings "$(slots | sed "s#, '$SLOT'##; s#'$SLOT', ##; s#'$SLOT'##")"
  gsettings reset-recursively $KEYS.custom-keybinding:$SLOT
  systemctl --user daemon-reload
  echo "Removed. Settings (~/.config/agentos) and history (~/.local/share/agentos) are still there. SearXNG, if you got it, is a container image (podman rmi). The converters are in ~/.local/share/agentos/converters (1.9 GB). The browser profile with its logins is in ~/.local/share/agentos/browser."
  exit
fi

cd "$REPO"
cargo build --release -p agentd
scripts/build-window.sh
# Reads and exports office files and PDF; 1.9 GB, made once.
[ -e ~/.local/share/agentos/converters ] || scripts/build-converters.sh
# Runs the Firefox window of the assistant; 26 MB. It is off until the settings name it (`browser`).
[ -e ~/.local/share/agentos/agent-browser ] || scripts/get-agent-browser.sh
# Email and calendar; 41 MB. Off until the settings name them (`email`, `calendar`).
[ -e ~/.local/share/agentos/himalaya ] && [ -e ~/.local/share/agentos/calendula ] || scripts/get-pim-tools.sh
# Gives email and calendar the Google login of GNOME, when the settings name it.
install -m755 scripts/google-token.sh ~/.local/share/agentos/google-token
mkdir -p "$BIN" "$(dirname "$UNIT")" "$(dirname "$BUS")" "$(dirname "$MENU")"
install -m755 target/release/agentos-agentd target/fedora/release/agentos target/fedora/release/agentos-question "$BIN/"
[ -e ~/.config/agentos/config.yaml ] || install -Dm600 crates/agentd/config.example.yaml ~/.config/agentos/config.yaml

# D-Bus starts the service when the window needs it; systemd stops llama-server together with it.
cat > "$UNIT" <<EOF
[Unit]
Description=AgentOS assistant service

[Service]
Type=dbus
BusName=org.agentos.Agent1
ExecStart=%h/.local/bin/agentos-agentd
Restart=on-failure
RestartSec=2
NoNewPrivileges=yes
# The service closes its Firefox itself; that needs the helper programs to be there still.
KillMode=mixed
TimeoutStopSec=20
EOF
cat > "$BUS" <<EOF
[D-BUS Service]
Name=org.agentos.Agent1
Exec=/bin/false
SystemdService=agentos-agentd.service
EOF
install -Dm644 crates/window/data/org.agentos.Window.png "$ICON"
rm -f "$OLD_ICON"
cat > "$MENU" <<EOF
[Desktop Entry]
Type=Application
Name=AgentOS
Comment=Ask about your files and this computer
Exec=$BIN/agentos
Icon=org.agentos.Window
Categories=Utility;
StartupNotify=true
EOF
systemctl --user daemon-reload
gdbus call --session --dest org.freedesktop.DBus --object-path / --method org.freedesktop.DBus.ReloadConfig >/dev/null
systemctl --user try-restart agentos-agentd

K=$KEYS.custom-keybinding:$SLOT
gsettings set $K name AgentOS
gsettings set $K command "$BIN/agentos"
gsettings set $K binding "$SHORTCUT"
case "$(slots)" in
  *"$SLOT"*) ;;
  "[]") gsettings set $KEYS custom-keybindings "['$SLOT']" ;;
  *) gsettings set $KEYS custom-keybindings "$(slots | sed "s#]\$#, '$SLOT']#")" ;;
esac
echo "Installed. Shortcut: $SHORTCUT"
