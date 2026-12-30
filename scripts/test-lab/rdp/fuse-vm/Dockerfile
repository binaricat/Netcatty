FROM netcatty-fuse-base:1 AS guest
RUN apt-get update && apt-get install -y --no-install-recommends fuse=2.9.9-6+b1 busybox-static cpio kmod \
    && apt-get download linux-image-6.1.0-58-cloud-amd64=6.1.194-1 \
    && dpkg-deb -x linux-image-*.deb /pkg && rm linux-image-*.deb \
    && mv /pkg/lib/modules /usr/lib/ && mv /pkg/boot/vmlinuz-* /kernel && rm -rf /pkg \
    && chmod 644 /kernel && depmod -a "$(ls /lib/modules)" \
    && sed -i 's/^rdpdr=false/rdpdr=true/' /etc/xrdp/xrdp.ini \
    && rm -rf /var/lib/apt/lists/* /usr/share/doc /usr/share/man /usr/share/locale
COPY fuse-vm/init fuse-vm/check.py /
RUN chmod 755 /init && find bin etc home lib lib64 media mnt opt root run sbin srv tmp usr var init check.py boot.sh desktop.py -xdev -print0 \
    | cpio --null -o -H newc | gzip -1 > /ram.gz

FROM debian@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e
RUN apt-get update && apt-get install -y --no-install-recommends qemu-system-x86=1:7.2+dfsg-7+deb12u18+b3 socat xvfb xauth freerdp2-x11 \
    && rm -rf /var/lib/apt/lists/*
COPY --from=guest /kernel /ram.gz /
USER 65534:65534
ENV HOME=/tmp
CMD ["qemu-system-x86_64", "-accel", "tcg", "-cpu", "max", "-smp", "1", "-m", "1024", "-nodefaults", "-display", "none", "-no-reboot", "-serial", "file:/tmp/boot", "-serial", "unix:/tmp/control,server=on,wait=off", "-kernel", "/kernel", "-initrd", "/ram.gz", "-append", "console=ttyS0 rootfstype=ramfs quiet panic=1", "-nic", "user,model=virtio-net-pci,restrict=on,hostfwd=tcp::3389-:3389"]
