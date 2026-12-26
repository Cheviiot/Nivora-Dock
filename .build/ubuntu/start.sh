#!/bin/bash
set -euo pipefail
umask 077
: "${RDP_PASSWORD:?Set a strong RDP_PASSWORD}"
install -d -m 0755 /run/dbus
dbus-uuidgen --ensure=/etc/machine-id
dbus-daemon --system --fork --nopidfile
/usr/lib/systemd/systemd-logind &
timeout 15 gdbus wait --system org.freedesktop.login1
install -d -m 0700 -o desktop -g "$(id -gn desktop)" /run/user/1000
# Home is the sole data mount. Do not recursively alter user files.
install -d -m 0700 -o desktop -g "$(id -gn desktop)" /home/desktop
export XDG_RUNTIME_DIR=/run/user/1000
# Re-apply a timezone saved by Tuner because /etc is replaced on image updates.
zone_file=/home/desktop/.config/nivora/timezone
if [ -r "$zone_file" ]; then
    zone=$(head -n 1 "$zone_file" | tr -d '\r')
    case "$zone" in
        ''|/*|*..*) ;;
        *)
            if [ -f "/usr/share/zoneinfo/$zone" ]; then
                real=$(realpath "/usr/share/zoneinfo/$zone")
                case "$real" in
                    /usr/share/zoneinfo/*)
                        ln -sf "$real" /etc/localtime
                        printf '%s\n' "$zone" > /etc/timezone
                        ;;
                esac
            fi
            ;;
    esac
fi
exec runuser -u desktop -- dbus-run-session -- /usr/local/bin/desktop-session
