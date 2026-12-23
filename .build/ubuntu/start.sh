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
exec runuser -u desktop -- dbus-run-session -- /usr/local/bin/desktop-session
