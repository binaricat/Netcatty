FROM debian@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    tigervnc-standalone-server tigervnc-common tigervnc-tools python3-minimal xterm xauth fonts-dejavu-core openssl procps \
    && rm -rf /var/lib/apt/lists/*
COPY boot.sh /boot.sh
RUN chmod 755 /boot.sh
EXPOSE 5900
CMD ["/boot.sh"]
