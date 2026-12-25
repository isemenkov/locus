FROM rust:1.100.0-trixie AS xwayland-satellite

RUN apt-get update \
 && apt-get install -y --no-install-recommends clang libclang-dev pkg-config libxcb1-dev libxcb-cursor-dev \
 && rm -rf /var/lib/apt/lists/*
RUN cargo install --locked --root /opt/xwayland-satellite \
      --git https://github.com/Supreeeme/xwayland-satellite --tag v0.8.3 xwayland-satellite

FROM rust:1.100.0-trixie AS libdisplay-info

RUN apt-get update \
 && apt-get install -y --no-install-recommends meson ninja-build hwdata python3 \
 && rm -rf /var/lib/apt/lists/*
RUN git clone --depth 1 --branch 0.4.0 https://gitlab.freedesktop.org/emersion/libdisplay-info.git /src \
 && meson setup /build /src --prefix=/usr/local --buildtype=release \
 && meson install -C /build --destdir /opt/libdisplay-info

FROM rust:1.100.0-trixie AS dev

ARG UID=1000
ARG GID=1000

RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      clang \
      libclang-dev \
      pkg-config \
      libwayland-dev \
      libxkbcommon-dev \
      libudev-dev \
      libinput-dev \
      libseat-dev \
      libpam0g-dev \
      libdrm-dev \
      libgbm-dev \
      libegl-dev \
      libgles-dev \
      libpixman-1-dev \
      libegl-mesa0 \
      libgl1-mesa-dri \
      libpipewire-0.3-dev \
      libspa-0.2-dev \
      dbus-daemon \
      xwayland \
      libxcb-cursor0 \
      xterm \
 && rm -rf /var/lib/apt/lists/*
COPY --from=xwayland-satellite /opt/xwayland-satellite/bin/xwayland-satellite /usr/local/bin/
# Trixie ships libdisplay-info 0.2 (soname 2); hosts like Arch ship 0.4 (soname 4).
COPY --from=libdisplay-info /opt/libdisplay-info/usr/local/ /usr/local/
RUN ldconfig

RUN rustup component add clippy rustfmt

RUN apt-get update \
 && apt-get install -y --no-install-recommends desktop-file-utils shellcheck linux-perf \
 && rm -rf /var/lib/apt/lists/*

RUN curl -fsSL "https://github.com/cargo-bins/cargo-binstall/releases/download/v1.28.0/cargo-binstall-$(uname -m)-unknown-linux-musl.tgz" \
      | tar -xz -C /usr/local/cargo/bin \
 && cargo binstall --no-confirm --locked cargo-nextest@0.9.152 cargo-deny@0.22.1 cargo-insta@1.49.0 cargo-mutants@27.1.0 inferno@0.12.8 \
 && rm -rf /usr/local/cargo/registry /usr/local/cargo/git

RUN groupadd -g "$GID" dev \
 && useradd -m -u "$UID" -g "$GID" -s /bin/bash dev \
 && install -d -o dev -g dev /usr/local/cargo/registry /usr/local/cargo/git /home/dev/target /workspace \
 && install -d -o dev -g dev -m 700 "/run/user/$UID"

USER dev
ENV CARGO_TARGET_DIR=/home/dev/target \
    XDG_RUNTIME_DIR=/run/user/$UID
WORKDIR /workspace
CMD ["bash"]

FROM dev AS gui

USER root
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      dbus-x11 \
      fonts-dejavu-core \
      fonts-jetbrains-mono \
      adwaita-icon-theme \
      mesa-utils \
      wayland-utils \
      wev \
      wlr-randr \
      wlopm \
      foot \
      fuzzel \
      grim \
      slurp \
      wl-clipboard \
      cliphist \
      swaylock \
      swayidle \
      mpv \
      weston \
      wf-recorder \
      firefox-esr \
      nautilus \
      gtk-4-examples \
      featherpad \
      x11-apps \
      x11-utils \
      copyq \
      pipewire \
      pipewire-bin \
      wireplumber \
      xdg-desktop-portal \
      xdg-desktop-portal-wlr \
      xdg-desktop-portal-gtk \
 && rm -rf /var/lib/apt/lists/* \
 && echo 'dev:dev' | chpasswd
COPY locus-session /usr/local/bin/
ENV LANG=C.UTF-8
USER dev
