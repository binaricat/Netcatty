#!/usr/bin/env python3
"""Run the pinned Electron renderer, SSH bridge and script bridge against an isolated OpenSSH server."""
import json
import os
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile

lab = Path(__file__).resolve().parent
source = Path(sys.argv[1]).resolve(strict=True)
server_lab = Path(os.environ.get("NETCATTY_TEST_LAB", lab))
sys.path.insert(0, str(server_lab))
openssh = runpy.run_path(str(server_lab / "session-cwd-x11.py"))["openssh"]
with openssh() as (container, port, password), tempfile.TemporaryDirectory() as directory:
    connection = Path(directory) / "connection.json"
    connection.write_text(json.dumps({"container":container, "port":port, "password":password}))
    subprocess.run(["xvfb-run", "-a", "dbus-run-session", "--", "node",
                    str(lab / "local-reconnect-reference.cjs"), str(source), sys.argv[2] if len(sys.argv) > 2 else "--script-runs"],
                   check=True, env={**os.environ, "NETCATTY_PROMPT_SSH":str(connection)})
