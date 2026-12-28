# Native on both Linux runners. Do not link release payloads on the Ubuntu host.
FROM almalinux:8@sha256:768bedc30fe0a536adb0a65d2eddb7caad364e514fbddd0ae9e026975f590342
RUN set -eu; \
    test "$(getconf GNU_LIBC_VERSION)" = 'glibc 2.28'; \
    nasm=''; if [ "$(uname -m)" = x86_64 ]; then nasm=nasm; fi; \
    dnf --enablerepo=powertools --setopt=install_weak_deps=False --setopt=tsflags=nodocs -y install \
        gcc gcc-c++ make perl-core $nasm cmake clang clang-libs pkgconf-pkg-config python3.11 \
        git tar xz gzip diffutils patch which openssl-devel alsa-lib-devel libxkbcommon-x11-devel \
        libxcb-devel libX11-devel libXi-devel libXrender-devel wayland-devel fontconfig-devel \
        dbus-devel systemd-devel vulkan-loader-devel gtk3-devel libzstd-devel zlib-devel; \
    if [ -n "$nasm" ]; then which nasm; fi; \
    dnf clean all
