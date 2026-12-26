#!/bin/bash
set -euo pipefail
umask 077
export XDG_CURRENT_DESKTOP=GNOME XDG_SESSION_DESKTOP=gnome XDG_SESSION_TYPE=wayland
export GDK_BACKEND=wayland WAYLAND_DISPLAY=wayland-0
export LIBGL_ALWAYS_SOFTWARE="${LIBGL_ALWAYS_SOFTWARE:-1}"
export GSETTINGS_BACKEND=dconf
export XDG_CONFIG_HOME="${XDG_CONFIG_HOME:-$HOME/.config}" XDG_DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
locale_file="$XDG_CONFIG_HOME/nivora/locale"
if [[ -f "$locale_file" && -r "$locale_file" ]]; then
    case "$(<"$locale_file")" in
        ru_RU.UTF-8) export LANG=ru_RU.UTF-8 ;;
        en_US.UTF-8) export LANG=en_US.UTF-8 ;;
    esac
fi
if [[ ! -e "$XDG_CONFIG_HOME/user-dirs.dirs" ]] && command -v xdg-user-dirs-update >/dev/null; then
    xdg-user-dirs-update || true
fi
tls="$XDG_DATA_HOME/gnome-remote-desktop"
python3 /usr/local/bin/rdp_tls.py "$tls"
grdctl --headless rdp set-tls-key "$tls/tls.key"
grdctl --headless rdp set-tls-cert "$tls/tls.crt"
# Keep GNOME and the web gateway on the same Umbrel credential after restores.
grdctl --headless rdp set-credentials desktop "$RDP_PASSWORD"
unset RDP_PASSWORD
if [[ ! -e "$tls/.desktop-defaults" ]]; then
    gsettings set org.gnome.desktop.input-sources sources "[('xkb', 'us'), ('xkb', 'ru')]"
    # The image includes the original GNOME backgrounds.
    gsettings set org.gnome.desktop.background picture-uri 'file:///usr/share/backgrounds/gnome/adwaita-l.jxl'
    gsettings set org.gnome.desktop.background picture-uri-dark 'file:///usr/share/backgrounds/gnome/adwaita-d.jxl'
    touch "$tls/.desktop-defaults"
fi
if [[ ! -e "$tls/.desktop-defaults-2" ]]; then
    gsettings set org.gnome.shell favorite-apps "['org.gnome.Nautilus.desktop', 'org.gnome.Console.desktop', 'org.gnome.TextEditor.desktop', 'org.gnome.Epiphany.desktop', 'org.gnome.Calculator.desktop', 'org.gnome.Loupe.desktop', 'org.gnome.SystemMonitor.desktop', 'org.altlinux.Tuner.desktop']"
    gsettings set org.gnome.desktop.session idle-delay uint32 0 || true
    gsettings set org.gnome.desktop.screensaver lock-enabled false || true
    gsettings set org.gnome.shell start-in-overview false || true
    touch "$tls/.desktop-defaults-2"
fi
gsettings set org.gnome.desktop.remote-desktop.rdp.headless enable true
gsettings set org.gnome.desktop.remote-desktop.rdp.headless negotiate-port false
dbus-update-activation-environment LANG XDG_CURRENT_DESKTOP XDG_SESSION_DESKTOP XDG_SESSION_TYPE WAYLAND_DISPLAY GDK_BACKEND
pipewire &
pw=$!
wireplumber &
wp=$!
pipewire-pulse &
pulse=$!
gnome-shell --headless --wayland &
shell=$!
trap 'kill "$shell" "$pw" "$wp" "$pulse" "${rdp:-}" 2>/dev/null || true' EXIT
timeout 60 gdbus wait --session org.gnome.Mutter.RemoteDesktop
# A headless container does not have the full GDM/systemd user session.
# Start user-facing GNOME settings services explicitly.
for daemon in keyboard media-keys sound color xsettings; do
    "/usr/libexec/gsd-$daemon" &
done
/usr/libexec/gnome-remote-desktop-daemon --headless --rdp-port 3389 &
rdp=$!
wait -n "$shell" "$rdp" "$pw" "$wp" "$pulse"
exit 1
