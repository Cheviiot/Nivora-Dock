FROM golang:1.27.4 AS link
WORKDIR /src
COPY link/ .
RUN go mod tidy && go mod verify && go test -v . && CGO_ENABLED=0 go build -trimpath -o /link .

FROM node:22-trixie-slim
ENV LANG=C.UTF-8
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    ca-certificates sudo tini git git-lfs gh openssh-client curl unzip jq ripgrep fd-find \
    build-essential clang lld llvm cmake ninja-build pkg-config libssl-dev libsqlite3-dev \
    python3 python3-venv python3-pip python3-numpy python3-pil python3-qrcode golang-go \
    xvfb xauth xdotool scrot weston openbox dbus-daemon at-spi2-core chromium \
    fonts-dejavu-core libxkbcommon-x11-dev libwayland-dev libxcb1-dev libx11-dev \
    libfontconfig-dev libfreetype-dev libglib2.0-dev libgl-dev libvulkan-dev mesa-vulkan-drivers \
    && rm -rf /var/lib/apt/lists/* \
    && usermod -l opencode -d /home/opencode -m node && groupmod -n opencode node \
    && echo 'opencode ALL=(ALL) NOPASSWD: ALL' >/etc/sudoers.d/opencode \
    && chmod 0440 /etc/sudoers.d/opencode && visudo -c
COPY --from=ghcr.io/astral-sh/uv:0.8.22 /uv /uvx /usr/local/bin/
RUN npm install -g @opencode/cli@2.5.1 @playwright/mcp@0.0.68 typescript@5 pnpm@10 bun@1 \
    && opencode --version && npm cache clean --force
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo
RUN curl -fsSL https://sh.rustup.rs -o /tmp/install-rust && \
    sh /tmp/install-rust -y --no-modify-path --profile minimal --component rustfmt,clippy,rust-analyzer \
    && chown -R opencode:opencode /opt/rustup /opt/cargo
ENV HOME=/home/opencode CARGO_HOME=/home/opencode/.cargo PATH="/home/opencode/.local/bin:/home/opencode/.cargo/bin:/opt/cargo/bin:${PATH}"
COPY --from=link /link /usr/local/bin/opencode-link
COPY gateway /tmp/gateway
RUN cd /tmp/gateway && GO111MODULE=off go test -v . && GO111MODULE=off go build -o /usr/local/bin/opencode-gateway . && go clean -cache && rm -rf /tmp/gateway
COPY browser.cjs smoke.sh AGENTS.md opencode.json /opt/nivora/
COPY --chmod=755 start.sh desktop-test /usr/local/bin/
USER 1000:1000
WORKDIR /home/opencode
ENTRYPOINT ["/usr/bin/tini","--","/usr/local/bin/start.sh"]
