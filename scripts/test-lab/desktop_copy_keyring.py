"""Open an isolated Secret Service inside the test's disposable D-Bus/XDG session."""

from contextlib import contextmanager
import os
from pathlib import Path
import secrets
import shutil
import subprocess
import time


@contextmanager
def isolated_keyring():
    daemon = shutil.which("gnome-keyring-daemon")
    tool = shutil.which("secret-tool")
    if not daemon or not tool:
        raise RuntimeError("GNOME Keyring and libsecret-tools are required for the live profile test")
    control = Path(os.environ["XDG_RUNTIME_DIR"]) / "keyring"
    control.mkdir(mode=0o700)
    process = subprocess.Popen(
        [
            daemon,
            "--foreground",
            "--unlock",
            "--components=secrets",
            "--control-directory",
            control,
        ],
        stdin=subprocess.PIPE,
        stdout=subprocess.DEVNULL,
    )
    try:
        process.stdin.write(secrets.token_urlsafe(24).encode())
        process.stdin.close()
        for _ in range(100):
            reply = subprocess.run(
                ["busctl", "--user", "status", "org.freedesktop.secrets"],
                capture_output=True,
            )
            if reply.returncode == 0:
                break
            if process.poll() is not None:
                raise RuntimeError("GNOME Keyring exited before the Secret Service became available")
            time.sleep(0.05)
        else:
            raise RuntimeError("Isolated Secret Service did not become available")
        token = secrets.token_urlsafe(20)
        subprocess.run(
            [tool, "store", "--label", "Disposable test check", "fixture", "probe"],
            input=token,
            text=True,
            check=True,
            timeout=8,
        )
        saved = subprocess.check_output([tool, "lookup", "fixture", "probe"], text=True, timeout=8).strip()
        assert saved == token
        subprocess.run([tool, "clear", "fixture", "probe"], check=True, timeout=8)
        yield
    finally:
        process.terminate()
        process.wait(timeout=5)
