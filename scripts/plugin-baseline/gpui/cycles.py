"""Record resident memory in isolated GPUI window tests, not the user's running app."""
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import time

TESTS = {
    "database": "react_source::original_database_picker",
    "monitor": "react_source::original_monitor_panel",
    "notebook": "source_notebook::notebook_edits_and_releases_views",
}


def run(binary, packages, out, name, test, rounds=100):
    package = packages / f"{name}.ncpkg"
    digest = hashlib.sha256(package.read_bytes()).hexdigest()
    env = dict(os.environ, NETCATTY_SOURCE_PACKAGES=str(packages), SEED="0", TZ="UTC")
    case = f"shell::plugin_settings_tests::{test}"
    panels = test == "source_monitor::original_monitor_empty_panel_lifecycle"
    if panels:
        env["NETCATTY_PANEL_ROUNDS"] = str(rounds)
    if name == "graph":
        case = test
        env.update(NETCATTY_BASELINE_OUT=str(out), NETCATTY_BASELINE_PLUGIN=name,
                   NETCATTY_BASELINE_WIDTH="640", NETCATTY_BASELINE_THEME="dark",
                   NETCATTY_BASELINE_LOCALE="en", NETCATTY_GRAPH_CYCLES="1")
    cmd = [binary, "--ignored", "--exact", case, "--test-threads=1", "--nocapture"]
    log = out / f"{name}.log"
    samples = []
    allocator = {}
    start = time.monotonic()
    with log.open("w", encoding="utf-8") as file, subprocess.Popen(
        cmd, env=env,
        stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
    ) as child:
        for line in child.stdout:
            file.write(line)
            file.flush()
            usage = re.search(r"allocator blocks=(\d+) live=(\d+) reserved=(\d+)", line)
            if usage:
                allocator = dict(blocks=int(usage[1]), liveBytes=int(usage[2]),
                                 reservedBytes=int(usage[3]))
                footprint = re.search(r"footprint=(\d+) peak=(\d+)", line)
                if footprint:
                    allocator.update(footprintBytes=int(footprint[1]), peakBytes=int(footprint[2]))
            checkpoint = re.search(rf"{name} completed (\d+) cycles", line)
            if panels:
                checkpoint = re.search(rf"panel lifecycle (\d+)/{rounds}$", line)
                if checkpoint and int(checkpoint[1]) % 10 != 0:
                    continue
            if not checkpoint:
                continue
            result = subprocess.run(["ps", "-p", str(child.pid), "-o", "rss="],
                                    capture_output=True, text=True)
            # The worker can finish before ps attaches at the final checkpoint.
            rss = int(result.stdout) if result.stdout.strip().isdigit() else None
            samples.append(dict(cycle=int(checkpoint[1]), rssKiB=rss,
                                seconds=round(time.monotonic() - start, 3)))
            samples[-1].update(allocator)
            allocator = {}
        status = child.wait()
    if status or [s["cycle"] for s in samples] != list(range(10, rounds + 1, 10)):
        raise RuntimeError(f"Missing cycles or failed test, see {log}")
    if any(not s["rssKiB"] for s in samples[:-1]):
        raise RuntimeError(f"Missing resident memory samples, see {log}")
    print(name, [s["rssKiB"] for s in samples], flush=True)
    return dict(test=case, packageSha256=digest, samples=samples)


if __name__ == "__main__":
    binary = Path(os.environ["NETCATTY_TEST_BINARY"]).resolve(strict=True)
    packages = Path(os.environ["NETCATTY_SOURCE_PACKAGES"]).resolve(strict=True)
    out = Path(os.environ["NETCATTY_CYCLE_OUT"])
    out.mkdir(parents=True, exist_ok=False)
    tests = TESTS
    rounds = 100
    if os.getenv("NETCATTY_GRAPH_CYCLES") == "1":
        tests = {"graph": "runtime::plugin_host_views::capture_tests::native_plugin_viewport"}
    elif os.getenv("NETCATTY_DATABASE_RESTARTS") == "1":
        tests = {"database": TESTS["database"]}
    elif os.getenv("NETCATTY_PANEL_CYCLES") == "1":
        tests = {"monitor": "source_monitor::original_monitor_empty_panel_lifecycle"}
    elif os.getenv("NETCATTY_FIELDBOOK_CYCLES") == "1":
        tests = {"fieldbook": "source_notebook::fieldbook::independent_scroll_and_multiline"}
    elif os.getenv("NETCATTY_CONTEXT_CYCLES") == "1":
        tests = {"database": "source_sample::original_sqlite_context_menu"}
    elif os.getenv("NETCATTY_PALETTE_CYCLES") == "1":
        tests = {"database": "source_focus::palette::original_palette_shortcuts_toggle_from_button_and_input"}
    elif os.getenv("NETCATTY_CONNECTION_CYCLES") == "1":
        rounds = int(os.getenv("NETCATTY_CONNECTION_ROUNDS", "100"))
        if not (100 <= rounds <= 1000 and rounds % 10 == 0):
            raise ValueError("Connection rounds must be a multiple of ten between 100 and 1000")
        tests = {"database": "source_connection::original_neo4j_protocol_edit_cancel_reopen_and_release"}
    records = [run(binary, packages, out, name, test, rounds) for name, test in tests.items()]
    (out / "cycles.json").write_text(json.dumps(records, indent=2) + "\n", encoding="utf-8")
