"""Run with the test binary printed by dev-macos.py test --offline --print-test-binary."""
import os
from pathlib import Path
import plistlib
import subprocess
import sys
import tempfile
import uuid


def run(binary):
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp).resolve()
        bundle = root / "Log Probe.app"
        exe = bundle / "Contents/MacOS/probe"
        exe.parent.mkdir(parents=True)
        info = {
            "CFBundleName": "Log Probe",
            "CFBundleIdentifier": f"org.netcatty.log-probe-{uuid.uuid4()}",
            "CFBundleExecutable": "probe",
            "CFBundlePackageType": "APPL",
            "LSUIElement": True,
            "CFBundleDocumentTypes": [{
                "CFBundleTypeRole": "Viewer",
                "LSHandlerRank": "None",
                "LSItemContentTypes": ["public.plain-text"],
            }],
        }
        (bundle / "Contents/Info.plist").write_bytes(plistlib.dumps(info))
        subprocess.run(["swiftc", Path(__file__).with_suffix(".swift"), "-o", exe], check=True)
        subprocess.run(["codesign", "--force", "--sign", "-", bundle], check=True)
        env = dict(os.environ, NETCATTY_LOG_PROBE_APP=str(bundle),
                   NETCATTY_UI_TEST_PROFILE=str(root), HOME=str(root), TMPDIR=str(root))
        case = "shell::session_log_actions::open_tests::session_log_opens_in_selected_macos_application_and_keeps_choice_on_failure"
        result = subprocess.run([binary, "--ignored", "--exact", case, "--nocapture"],
                                env=env, check=True, text=True, stdout=subprocess.PIPE)
        print(result.stdout)
        if "1 passed" not in result.stdout:
            raise SystemExit("Missing macOS session log test")


if __name__ == "__main__":
    run(sys.argv[1])
