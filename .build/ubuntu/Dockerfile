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
    && DEB_BUILD_OPTIONS="nocheck parallel=3" dpkg-buildpackage -b -uc -us \
    && mkdir /out && cp ../gnome-remote-desktop_*_$(dpkg --print-architecture).deb /out/

FROM docker.io/library/node:24-bookworm-slim AS web-build
WORKDIR /src
COPY web/package*.json ./
RUN npm ci --omit=dev --ignore-scripts
COPY web/index.html web/desktop.css web/desktop.js web/icon.svg web/expose-text-input.mjs ./
RUN mkdir -p /out/vendor && cp index.html desktop.css desktop.js icon.svg /out/ \
    && cp node_modules/@devolutions/iron-remote-desktop/iron-remote-desktop.js /out/vendor/ \
    && cp node_modules/@devolutions/iron-remote-desktop-rdp/iron-remote-desktop-rdp.js /out/vendor/ \
    && node expose-text-input.mjs /out/vendor/iron-remote-desktop.js

FROM docker.io/library/golang:1.27.4 AS gateway-build
WORKDIR /src
COPY gateway/ .
RUN go test -v ./... && CGO_ENABLED=0 go build -trimpath -o /desktop-gateway .

FROM docker.io/library/ubuntu:26.10@sha256:29ac5e68db830ab61b7d77c1ffdb78c73f0631de88a5d77bf4399868f64f38dd AS tuner-build
ARG DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates curl meson ninja-build valac gcc gettext libadwaita-1-dev libpeas-2-dev libgee-0.8-dev libjson-glib-dev gobject-introspection libxml2-utils desktop-file-utils blueprint-compiler pkg-config libgnome-desktop-4-dev libgudev-1.0-dev
WORKDIR /opt
RUN curl --fail --location --retry 3 --connect-timeout 20 \
        https://altlinux.space/api/v1/repos/alt-gnome/Tuner/archive/0.7.4.tar.gz -o tuner.tar.gz \
    && echo "75e68ea1f390d61ca37023e101095f4861826d810bddb795fd68c2b44c0cadb9  tuner.tar.gz" | sha256sum -c - \
    && tar -xzf tuner.tar.gz \
    && meson setup /opt/build /opt/tuner --prefix=/usr --libdir=lib --buildtype=release \
    && meson compile -C /opt/build -j 3 \
    && DESTDIR=/opt/pkg meson install -C /opt/build \
    && meson install -C /opt/build
# Upstream base Tuner functionality: Tweaks pages (appearance, keyboard,
# pointer and shell/compositor) pinned to release 0.5.7.
# Ubuntu base images exclude package-owned .mo files; the packaging step puts
# Tuner translations under /usr/share/locale-langpack where Ubuntu reads them.
COPY tweaks-patch.py /opt/tweaks-patch.py
RUN curl --fail --location --retry 3 --connect-timeout 20 \
        https://altlinux.space/api/v1/repos/alt-gnome/TunerTweaks/archive/0.5.7.tar.gz -o tweaks.tar.gz \
    && echo "fb978bf4ce9b9bbbf25cb55ab9a42b4d851fb55c29b4c742951c44549c00489f  tweaks.tar.gz" | sha256sum -c - \
    && mkdir -p /opt/tweaks-src \
    && tar -xzf tweaks.tar.gz -C /opt/tweaks-src --strip-components=1 \
    && cd /opt/tweaks-src && python3 /opt/tweaks-patch.py && cd /opt \
    && meson setup /opt/tweaks-build /opt/tweaks-src --prefix=/usr --libdir=lib --buildtype=release \
    && meson compile -C /opt/tweaks-build -j 3 \
    && DESTDIR=/opt/pkg meson install -C /opt/tweaks-build
COPY tuner/ /opt/package/
RUN mkdir -p pkg/DEBIAN pkg/usr/lib/tuner/plugins pkg/usr/share/doc/nivora-tuner \
    && cp package/control pkg/DEBIAN/control \
    && echo "Architecture: $(dpkg --print-architecture)" >> pkg/DEBIAN/control \
    && cp package/plugins/* pkg/usr/lib/tuner/plugins/ \
    && cp tuner/LICENSE.txt pkg/usr/share/doc/nivora-tuner/copyright \
    && mkdir -p pkg/usr/share/locale-langpack/ru/LC_MESSAGES pkg/usr/share/locale-langpack/tr/LC_MESSAGES \
    && mv pkg/usr/share/locale/ru/LC_MESSAGES/*.mo pkg/usr/share/locale-langpack/ru/LC_MESSAGES/ \
    && mv pkg/usr/share/locale/tr/LC_MESSAGES/*.mo pkg/usr/share/locale-langpack/tr/LC_MESSAGES/ \
    && rm -rf pkg/usr/share/locale \
    && cd pkg/usr/share/applications \
    && cp org.altlinux.Tuner.desktop org.gnome.Settings.desktop \
    && echo NoDisplay=true >> org.gnome.Settings.desktop \
    && install -m 0755 /opt/package/gnome-control-center /opt/pkg/usr/bin/gnome-control-center \
    && dpkg-deb --build --root-owner-group /opt/pkg /opt/nivora-tuner.deb

FROM docker.io/library/ubuntu:26.10@sha256:29ac5e68db830ab61b7d77c1ffdb78c73f0631de88a5d77bf4399868f64f38dd AS desktop
COPY --from=tuner-build /opt/nivora-tuner.deb /opt/nivora-tuner.deb
ARG DEBIAN_FRONTEND=noninteractive
RUN apt-get update \
    && apt-get install -y --no-install-recommends /opt/nivora-tuner.deb \
    && rm /opt/nivora-tuner.deb \
    && apt-get install -y --no-install-recommends \
    ca-certificates locales sudo tini openssl procps iproute2 dbus dbus-daemon dbus-user-session \
    gnome-shell gnome-session gnome-settings-daemon gnome-remote-desktop at-spi2-core \
    nautilus gnome-console gnome-text-editor gnome-system-monitor gnome-calculator gnome-clocks \
    file-roller loupe papers epiphany-browser \
    gnome-keyring gnome-backgrounds language-pack-gnome-ru language-pack-ru dconf-service adwaita-icon-theme fonts-dejavu fonts-liberation fonts-noto-color-emoji \
    xdg-user-dirs xdg-user-dirs-gtk nano less unzip zip \
    pipewire pipewire-pulse wireplumber xdg-desktop-portal-gnome \
    libgl1-mesa-dri libegl-mesa0 mesa-vulkan-drivers \
    curl git python3 python3-argon2 xwayland \
    && rm -rf /var/lib/apt/lists/* \
    && locale-gen en_US.UTF-8 ru_RU.UTF-8 \
    && if getent passwd 1000 >/dev/null; then usermod -l desktop -d /home/desktop -m "$(getent passwd 1000 | cut -d: -f1)"; else useradd -m -u 1000 -s /bin/bash desktop; fi
RUN test -x /usr/bin/gnome-control-center \
    && test ! -L /usr/bin/gnome-control-center \
    && grep -q '/usr/bin/tuner' /usr/bin/gnome-control-center \
    && test ! -e /usr/share/applications/gnome-power-panel.desktop \
    && python3 -c "import gi; gi.require_version('Tuner','1'); from gi.repository import Tuner"
COPY --from=rdp-build /out/ /tmp/rdp/
RUN dpkg -i /tmp/rdp/*.deb && rm -rf /tmp/rdp \
    && printf '%s\n' 'desktop ALL=(ALL) NOPASSWD: ALL' > /etc/sudoers.d/desktop \
    && chmod 0440 /etc/sudoers.d/desktop && visudo -cf /etc/sudoers.d/desktop
COPY xkb-extra.py /tmp/xkb-extra.py
RUN python3 /tmp/xkb-extra.py && rm /tmp/xkb-extra.py
ENV LANG=en_US.UTF-8 GRD_CONTAINER_DISABLE_CLIPBOARD=1
COPY --chmod=755 start.sh /usr/local/bin/desktop-start
COPY rdp_tls.py /usr/local/bin/rdp_tls.py
COPY --chmod=755 session.sh /usr/local/bin/desktop-session
COPY --chmod=755 gateway-init.py /usr/local/bin/gateway-init.py
COPY --from=web-build /out/ /usr/local/share/ubuntu-web/
COPY --from=gateway-build /desktop-gateway /usr/local/bin/desktop-gateway
EXPOSE 3389 8080
ENTRYPOINT ["/usr/bin/tini", "-g", "--", "/usr/local/bin/desktop-start"]
