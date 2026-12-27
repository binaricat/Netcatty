FROM debian@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    xrdp=0.9.21.1-1+deb12u3 xorgxrdp=1:0.9.19-1 python3-tk=3.11.2-3 \
    xserver-xorg-core=2:21.1.7-3+deb12u13 fonts-dejavu-core=2.37-6 xauth=1:1.1.2-1 openssl=3.0.22-1~deb12u2 \
    && rm -rf /var/lib/apt/lists/* /etc/xrdp/cert.pem /etc/xrdp/key.pem \
    && sed -i 's/^security_layer=.*/security_layer=tls/;s/^autorun=.*/autorun=Xorg/' /etc/xrdp/xrdp.ini \
    && printf '#!/bin/sh\nexec python3 /desktop.py\n' > /etc/xrdp/startwm.sh
# Electron needs DRDYNVC for display control. Keep device and clipboard sharing off.
RUN sed -i -E 's/^allow_channels=.*/allow_channels=true/;s/^(rdpdr|rdpsnd|cliprdr|rail|xrdpvr|tcutils)=.*/\1=false/' /etc/xrdp/xrdp.ini
COPY desktop.py boot.sh /
CMD ["sh", "/boot.sh"]
