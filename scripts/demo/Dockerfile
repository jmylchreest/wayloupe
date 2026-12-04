FROM archlinux:base

RUN pacman -Syu --noconfirm --needed \
    base-devel clang git git-lfs rustup libdisplay-info libglvnd \
    libinput seatd libxkbcommon pango pipewire systemd-libs wayland mesa \
    chromium kitty ffmpeg python ttf-dejavu xorg-server-xvfb xorg-xauth \
    && pacman -Scc --noconfirm

ARG NIRI_REVISION=531038d81871ab68c5d279156333ff52bee4df4b
WORKDIR /work
COPY rust-toolchain.toml Cargo.toml Cargo.lock ./
COPY crates ./crates
RUN cargo build --locked --release --bin wayloupe \
    && install target/release/wayloupe /usr/local/bin/wayloupe \
    && rm -rf target
RUN git init /tmp/niri \
    && git -C /tmp/niri fetch --depth=1 https://github.com/niri-wm/niri.git "$NIRI_REVISION" \
    && git -C /tmp/niri checkout --detach FETCH_HEAD \
    && cargo build --locked --release --no-default-features --manifest-path /tmp/niri/Cargo.toml \
    && install /tmp/niri/target/release/niri /usr/local/bin/niri \
    && rm -rf /tmp/niri /root/.cargo /root/.rustup

COPY scripts ./scripts
ENV WAYLOUPE_DEMO_BIN=/usr/local/bin/wayloupe WAYLOUPE_DEMO_CONTAINER=1 HOME=/tmp
ENTRYPOINT ["/work/scripts/record-demo.sh", "--output", "/output"]
