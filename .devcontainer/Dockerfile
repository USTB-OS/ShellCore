FROM debian:trixie-slim

# Debian trixie ships qemu-system-loongarch64 in qemu-system-misc.
# The LoongArch virtio-net-pci device uses the ROM from ipxe-qemu.
RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        bc \
        bison \
        build-essential \
        ca-certificates \
        curl \
        e2fsprogs \
        flex \
        gcc-loongarch64-linux-gnu \
        gcc-riscv64-linux-gnu \
        gdb-multiarch \
        gh \
        git \
        ipxe-qemu \
        libc6-dev-riscv64-cross \
        libc6-dev-loong64-cross \
        libelf-dev \
        libssl-dev \
        qemu-efi-loongarch64 \
        python3 \
        qemu-system-misc \
        qemu-system-riscv \
        xz-utils \
    && rm -rf /var/lib/apt/lists/*

RUN useradd --create-home --shell /bin/bash vscode

ENV CARGO_HOME=/home/vscode/.cargo \
    RUSTUP_HOME=/home/vscode/.rustup
ENV PATH="${CARGO_HOME}/bin:${PATH}"
ARG RUSTUP_DIST_SERVER=https://rsproxy.cn
ARG RUSTUP_UPDATE_ROOT=https://rsproxy.cn/rustup
ENV RUSTUP_DIST_SERVER=${RUSTUP_DIST_SERVER} \
    RUSTUP_UPDATE_ROOT=${RUSTUP_UPDATE_ROOT}

USER vscode

RUN curl --proto '=https' --tlsv1.2 --retry 3 --connect-timeout 15 -fsSLo /tmp/rustup-init.sh https://sh.rustup.rs \
    && sh /tmp/rustup-init.sh -y --no-modify-path --default-toolchain none \
    && rm /tmp/rustup-init.sh

# Keep partial downloads across failed builds. rustup reads the pinned project file.
COPY rust-toolchain.toml /tmp/shellcore-toolchain/rust-toolchain.toml
RUN --mount=type=cache,id=shellcore-rustup,target=/home/vscode/.rustup/downloads,uid=1000,gid=1000,sharing=locked \
    set -eu; cd /tmp/shellcore-toolchain; \
    (while sleep 15; do du -sh "$RUSTUP_HOME/downloads"; done) & monitor=$!; \
    trap 'kill "$monitor" 2>/dev/null || true' EXIT; \
    for server in "$RUSTUP_DIST_SERVER" "$RUSTUP_DIST_SERVER" https://static.rust-lang.org; do \
        echo "Installing project toolchain from $server"; \
        if RUSTUP_DIST_SERVER="$server" timeout 10m rustup toolchain install --no-self-update; then \
            toolchain="$(rustup show active-toolchain)"; \
            rustup default "${toolchain%% *}"; \
            exit 0; \
        fi; \
    done; exit 1

RUN --mount=type=cache,id=shellcore-cargo,target=/home/vscode/.cargo/registry,uid=1000,gid=1000 \
    cargo install cargo-binutils --version 0.4.0 --locked \
    && rust-objcopy --version
