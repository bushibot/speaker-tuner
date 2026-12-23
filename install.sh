#!/bin/bash
# Installs Speaker Tuner for the current user. --uninstall removes it.
set -e
bin="$HOME/.local/bin/speaker-tuner"
menu="${XDG_DATA_HOME:-$HOME/.local/share}/applications/speaker-tuner.desktop"
unit="$HOME/.config/systemd/user/speaker-tuner.service"
if [ "$1" = "--uninstall" ]; then
    systemctl --user disable --now speaker-tuner 2>/dev/null || true
    rm -f "$bin" "$menu" "$unit"
    systemctl --user daemon-reload
    echo "Removed. Your settings are still in ${XDG_CONFIG_HOME:-$HOME/.config}/speaker-tuner"
    exit 0
fi
missing=""
for c in python3 pactl paplay pw-cli pipewire systemctl; do command -v "$c" >/dev/null || missing="$missing $c"; done
python3 -c 'import cairo, gi; gi.require_version("Gtk", "3.0"); gi.require_foreign("cairo")' 2>/dev/null || missing="$missing GTK3-for-Python(python-gobject,python-cairo)"
[ -z "$missing" ] || { echo "Missing:$missing" >&2; exit 1; }
install -Dm755 "$(dirname "$(realpath "$0")")/speaker-tuner" "$bin"
mkdir -p "$(dirname "$menu")"
cat > "$menu" <<D
[Desktop Entry]
Type=Application
Name=Speaker Tuner
Comment=See, test and time-align your speakers
Exec="$bin"
Icon=audio-speakers
Categories=AudioVideo;Audio;Settings;
D
chmod +x "$menu"
echo "Installed. Run speaker-tuner, or open Speaker Tuner from your menu."
