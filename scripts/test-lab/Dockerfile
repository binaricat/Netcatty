FROM alpine:3.21

RUN apk add --no-cache \
    openssh \
    openssh-sftp-server \
    bash \
    tmux \
    python3 \
    curl \
    procps \
    coreutils \
    iproute2 \
    file \
    tar \
    gzip \
    bzip2 \
    xz \
    zstd \
    zip \
    unzip

# Create testuser with password auth + bash shell
RUN adduser -D -s /bin/bash testuser && \
    echo "testuser:netcatty-test-pw" | chpasswd && \
    mkdir -p /home/testuser/.ssh /home/testuser/sftp-fixtures/subdir && \
    chmod 700 /home/testuser/.ssh

# Pre-seed SFTP & terminal fixtures
RUN printf "Hello from netcatty-gpui-test-host\nLine 2\n" > /home/testuser/sftp-fixtures/hello.txt && \
    printf "Nested file content\n" > /home/testuser/sftp-fixtures/subdir/nested.txt && \
    printf "中文 UTF-8 测试内容\n" > "/home/testuser/sftp-fixtures/测试文件.txt" && \
    printf "# 日本語テスト\n" > "/home/testuser/sftp-fixtures/日本語.md" && \
    dd if=/dev/urandom of=/home/testuser/sftp-fixtures/sample-1mb.bin bs=1024 count=1024 2>/dev/null && \
    ln -s hello.txt /home/testuser/sftp-fixtures/link-to-hello.txt && \
    ln -s /nonexistent/target /home/testuser/sftp-fixtures/broken-link && \
    printf '#!/bin/bash\necho "script ok"\n' > /home/testuser/sftp-fixtures/script.sh && \
    chmod 755 /home/testuser/sftp-fixtures/script.sh && \
    chown -R testuser:testuser /home/testuser

# Configure OpenSSH for comprehensive client testing
RUN ssh-keygen -A
COPY sshd_config /etc/ssh/sshd_config

COPY http_echo.py /usr/local/bin/http_echo.py
COPY telnet_stub.py /usr/local/bin/telnet_stub.py
COPY entrypoint.sh /usr/local/bin/entrypoint.sh
RUN chmod +x /usr/local/bin/http_echo.py /usr/local/bin/telnet_stub.py /usr/local/bin/entrypoint.sh

EXPOSE 22 2323

ENTRYPOINT ["/usr/local/bin/entrypoint.sh"]
