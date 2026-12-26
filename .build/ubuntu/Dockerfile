# Build the distro security-patched GNOME Remote Desktop package with one
# container-specific guard. Used until upstream handles unavailable FUSE.
FROM docker.io/library/ubuntu:26.10@sha256:29ac5e68db830ab61b7d77c1ffdb78c73f0631de88a5d77bf4399868f64f38dd AS rdp-build
ARG DEBIAN_FRONTEND=noninteractive
RUN sed -i 's/^Types: deb$/Types: deb deb-src/' /etc/apt/sources.list.d/ubuntu.sources \
    && apt-get update \
    && apt-get install -y --no-install-recommends dpkg-dev python3 ca-certificates \
    && apt-get build-dep -y --no-install-recommends gnome-remote-desktop
WORKDIR /build
COPY container-rdp.py /build/container-rdp.py
RUN apt-get source gnome-remote-desktop \
    && cd gnome-remote-desktop-*/ \
    && python3 /build/container-rdp.py \
    && DEB_BUILD_OPTIONS=nocheck dpkg-buildpackage -b -uc -us \
    && mkdir /out && cp ../gnome-remote-desktop_*_$(dpkg --print-architecture).deb /out/

FROM docker.io/library/node:24-bookworm-slim AS web-build
WORKDIR /src
COPY web/package*.json ./
RUN npm ci --omit=dev --ignore-scripts
COPY web/index.html web/desktop.css web/desktop.js web/icon.svg web/disable-clipboard.mjs ./
RUN mkdir -p /out/vendor && cp index.html desktop.css desktop.js icon.svg /out/ \
    && cp node_modules/@devolutions/iron-remote-desktop/iron-remote-desktop.js /out/vendor/ \
    && cp node_modules/@devolutions/iron-remote-desktop-rdp/iron-remote-desktop-rdp.js /out/vendor/ \
    && node disable-clipboard.mjs /out/vendor/iron-remote-desktop.js

FROM docker.io/library/golang:1.27.4 AS gateway-build
WORKDIR /src
COPY gateway/ .
RUN go test -v ./... && CGO_ENABLED=0 go build -trimpath -o /desktop-gateway .

FROM docker.io/library/ubuntu:26.10@sha256:29ac5e68db830ab61b7d77c1ffdb78c73f0631de88a5d77bf4399868f64f38dd AS desktop
ARG DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates locales sudo tini openssl procps iproute2 dbus dbus-daemon dbus-user-session \
    gnome-shell gnome-session gnome-settings-daemon gnome-remote-desktop gnome-control-center \
    nautilus gnome-console gnome-text-editor gnome-system-monitor \
    gnome-keyring gnome-backgrounds language-pack-gnome-ru language-pack-ru dconf-service adwaita-icon-theme fonts-dejavu fonts-liberation \
    pipewire pipewire-pulse wireplumber xdg-desktop-portal-gnome \
    libgl1-mesa-dri libegl-mesa0 mesa-vulkan-drivers \
    curl git python3 python3-argon2 xwayland \
    && rm -rf /var/lib/apt/lists/* \
    && locale-gen en_US.UTF-8 ru_RU.UTF-8 \
    && if getent passwd 1000 >/dev/null; then usermod -l desktop -d /home/desktop -m "$(getent passwd 1000 | cut -d: -f1)"; else useradd -m -u 1000 -s /bin/bash desktop; fi
# Only mask panels without GNOME static visibility callbacks. Keep original
# desktop files intact so a system package update cannot undo this override.
RUN mkdir -p /usr/local/share/applications && \
    for panel in network bluetooth power printers color; do \
      printf '[Desktop Entry]\nType=Application\nName=Hidden\nHidden=true\nExec=false\n' \
        > "/usr/local/share/applications/gnome-$panel-panel.desktop" || exit 1; \
    done
COPY --from=rdp-build /out/ /tmp/rdp/
RUN dpkg -i /tmp/rdp/*.deb && rm -rf /tmp/rdp \
    && printf '%s\n' 'desktop ALL=(ALL) NOPASSWD: ALL' > /etc/sudoers.d/desktop \
    && chmod 0440 /etc/sudoers.d/desktop && visudo -cf /etc/sudoers.d/desktop
ENV LANG=en_US.UTF-8 GRD_CONTAINER_DISABLE_CLIPBOARD=1
COPY --chmod=755 start.sh /usr/local/bin/desktop-start
COPY rdp_tls.py /usr/local/bin/rdp_tls.py
COPY --chmod=755 session.sh /usr/local/bin/desktop-session
COPY --chmod=755 gateway-init.py /usr/local/bin/gateway-init.py
COPY --from=web-build /out/ /usr/local/share/ubuntu-web/
COPY --from=gateway-build /desktop-gateway /usr/local/bin/desktop-gateway
EXPOSE 3389 8080
ENTRYPOINT ["/usr/bin/tini", "-g", "--", "/usr/local/bin/desktop-start"]
