FROM docker.io/library/ubuntu:26.10@sha256:29ac5e68db830ab61b7d77c1ffdb78c73f0631de88a5d77bf4399868f64f38dd
ARG DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates locales sudo tini openssl procps iproute2 dbus dbus-daemon dbus-user-session \
    gnome-shell gnome-session gnome-settings-daemon gnome-remote-desktop gnome-control-center \
    nautilus gnome-console gnome-text-editor gnome-system-monitor \
    gnome-keyring dconf-service adwaita-icon-theme fonts-dejavu fonts-liberation \
    pipewire pipewire-pulse wireplumber xdg-desktop-portal-gnome \
    libgl1-mesa-dri libegl-mesa0 mesa-vulkan-drivers \
    curl git python3 xwayland \
    && rm -rf /var/lib/apt/lists/* \
    && locale-gen en_US.UTF-8 ru_RU.UTF-8 \
    && if getent passwd 1000 >/dev/null; then usermod -l desktop -d /home/desktop -m "$(getent passwd 1000 | cut -d: -f1)"; else useradd -m -u 1000 -s /bin/bash desktop; fi
ENV LANG=en_US.UTF-8
COPY --chmod=755 start.sh /usr/local/bin/desktop-start
COPY --chmod=755 session.sh /usr/local/bin/desktop-session
EXPOSE 3389
ENTRYPOINT ["/usr/bin/tini", "-g", "--", "/usr/local/bin/desktop-start"]
