"""Verify the pinned Electron tab actions against disposable xrdp and real Xorg receivers."""
import argparse
import os
from pathlib import Path
import runpy
import subprocess

HERE = Path(__file__).resolve().parent
desktop_service = runpy.run_path(str(HERE / "verify-desktop-copy.py"))["desktop_service"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("electron_checkout", type=Path)
    args = parser.parse_args()
    with desktop_service("rdp") as service:
        container = service["NETCATTY_RDP_FIXTURE"]
        # Click xrdp's own login screen to start a distinct, authenticated Xorg
        # session. Make its confirmation button reachable at the canvas centre
        # for every display size. Credentials belong only to this container.
        config = """
import configparser, sys
path = '/etc/xrdp/xrdp.ini'
settings = configparser.ConfigParser(strict=False, interpolation=None)
settings.optionxform = str
settings.read(path)
settings['Globals'].update({
    'autorun':'Xorg', 'ls_width':'800', 'ls_height':'480',
    'ls_btn_ok_x_pos':'0', 'ls_btn_ok_y_pos':'0',
    'ls_btn_ok_width':'800', 'ls_btn_ok_height':'480',
    'ls_btn_cancel_x_pos':'700', 'ls_btn_cancel_y_pos':'0',
})
settings['Xorg']['username'] = 'copyfixture'
settings['Xorg']['password'] = sys.stdin.read().strip()
with open(path, 'w') as output:
    settings.write(output, space_around_delimiters=False)
"""
        subprocess.run(["docker", "exec", "-i", container, "python3", "-c", config],
                       input=service["NETCATTY_RDP_TEST_PASSWORD"], text=True, check=True)
        subprocess.run(["docker", "exec", container, "sh", "-ec",
                        "pkill -x xrdp; while pgrep -x xrdp >/dev/null; do sleep .05; done; /usr/sbin/xrdp"],
                       check=True, timeout=10)
        subprocess.run(["xvfb-run", "-a", "node", HERE / "desktop-copy-reference.cjs",
                        args.electron_checkout.resolve(), "--rdp-live-copy"],
                       env={**os.environ, **service}, check=True)


if __name__ == "__main__":
    main()
