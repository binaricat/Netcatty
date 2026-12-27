#!/usr/bin/python3
"""Hold the first real OpenSSH worker that opens the selected download or upload."""

import os, signal, subprocess
import resource
from pathlib import Path

# Debian and the repository's Alpine test image install the same subsystem in different directories.
server_binary = next(
    Path(directory) / "sftp-server"
    for directory in ("/usr/lib/openssh", "/usr/lib/ssh")
    if (Path(directory) / "sftp-server").is_file()
)
control = Path("/tmp/netcatty-gated-read-path")
target = (
    control.read_bytes() if control.exists() else b"/home/nctclone/park-transfer.bin"
)


# A test-controlled file-size limit then produces EFBIG without killing the real subsystem.
def ignore_size_signal():
    signal.signal(signal.SIGXFSZ, signal.SIG_IGN)
    if Path("/tmp/netcatty-limit-active").exists():
        _, hard = resource.getrlimit(resource.RLIMIT_FSIZE)
        resource.setrlimit(resource.RLIMIT_FSIZE, (1024 * 1024, hard))


server = subprocess.Popen(
    [str(server_binary), "-l", "VERBOSE", "-e"],
    stderr=subprocess.PIPE,
    preexec_fn=ignore_size_signal
    if Path("/tmp/netcatty-file-size-limit").exists()
    else None,
)
write_gate = Path("/tmp/netcatty-gated-write").exists()
with open("/tmp/netcatty-sftp-requests.log", "ab", buffering=0) as log:
    for line in server.stderr:
        log.write(line)
        matched = (
            (b'open "' in line and b"WRITE" in line)
            if write_gate
            else (b'open "' + target + b'"' in line and b"READ" in line)
        )
        if matched:
            try:
                Path("/tmp/netcatty-gate-claimed").touch(exist_ok=False)
            except FileExistsError:
                continue
            os.kill(server.pid, signal.SIGSTOP)
            Path("/tmp/stalled-transfer").write_text(str(server.pid))
raise SystemExit(server.wait())
