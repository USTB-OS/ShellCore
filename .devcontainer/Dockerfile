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
    && rm -rf /var/lib/apt/lists/*

RUN useradd --create-home --shell /bin/bash vscode

ENV CARGO_HOME=/home/vscode/.cargo \
    RUSTUP_HOME=/home/vscode/.rustup
ENV PATH="${CARGO_HOME}/bin:${PATH}"

USER vscode

# Read the pinned nightly, components, and targets from the project toolchain file.
COPY rust-toolchain.toml /tmp/shellcore-toolchain/rust-toolchain.toml
RUN cd /tmp/shellcore-toolchain \
    && curl --proto '=https' --tlsv1.2 -fsSLo /tmp/rustup-init.sh https://sh.rustup.rs \
    && sh /tmp/rustup-init.sh -y --no-modify-path --default-toolchain none \
    && rm /tmp/rustup-init.sh \
    && rustup install --no-self-update \
    && toolchain="$(rustup show active-toolchain)" \
    && rustup default "${toolchain%% *}" \
    && cargo install cargo-binutils --version 0.4.0 --locked \
    && rust-objcopy --version
