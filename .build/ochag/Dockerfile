# syntax=docker/dockerfile:1
# Очаг: multi-stage server image (linux/amd64 and linux/arm64).
# Source snapshot from Sota (crates/ochag-*). Model files are verified by SHA-256.
FROM docker.io/library/rust:1.100-slim-trixie AS build
RUN apt-get update \
    && apt-get install -y --no-install-recommends build-essential cmake ca-certificates \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY src/Cargo.toml src/Cargo.lock ./
COPY src/crates ./crates
COPY src/docs/ochag/memory-standard.md ./docs/ochag/memory-standard.md
RUN cargo build --release --locked --bins
RUN strip target/release/ochag-server target/release/ochag target/release/ochag-admin || true

FROM debian:trixie-slim AS model
ARG MODEL_REV=761b726dd34fb83930e26aab4e9ac3899aa1fa78
ADD --chmod=644 --checksum=sha256:f80102d3f2a1229f387d3c81909990d8945513e347b0eab049f7de3c6f98c193 \
    https://huggingface.co/Xenova/multilingual-e5-small/resolve/${MODEL_REV}/onnx/model_quantized.onnx /models/multilingual-e5-small/model_quantized.onnx
ADD --chmod=644 --checksum=sha256:0b44a9d7b51c3c62626640cda0e2c2f70fdacdc25bbbd68038369d14ebdf4c39 \
    https://huggingface.co/Xenova/multilingual-e5-small/resolve/${MODEL_REV}/tokenizer.json /models/multilingual-e5-small/tokenizer.json

FROM debian:trixie-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates libstdc++6 \
    && rm -rf /var/lib/apt/lists/* \
    && mkdir -p /data \
    && chown 1000:1000 /data
COPY --from=build /src/target/release/ochag-server /usr/local/bin/ochag-server
COPY --from=build /src/target/release/ochag /usr/local/bin/ochag
COPY --from=build /src/target/release/ochag-admin /usr/local/bin/ochag-admin
COPY --from=model /models /models
ENV OCHAG_DATA=/data \
    OCHAG_BIND=0.0.0.0:8080 \
    OCHAG_MODEL_DIR=/models/multilingual-e5-small \
    OCHAG_EMBED_THREADS=2
EXPOSE 8080
USER 1000:1000
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --retries=3 CMD ["/usr/local/bin/ochag-server", "--healthcheck"]
ENTRYPOINT ["/usr/local/bin/ochag-server"]
