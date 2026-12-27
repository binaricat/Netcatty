"""Record resident memory while the terminal and workspace host surface cycles.

The test binary runs in its own process with a temporary profile, so the
samples describe the test process and never the user's running application.
"""
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time

CASE = "shell::plugin_requests::terminals::tests::window::terminal_cycles_release_their_resources"


def run(binary: Path, out: Path, rounds: int, leaks: bool) -> dict:
    env = dict(os.environ, NETCATTY_TERMINAL_ROUNDS=str(rounds), SEED="0", TZ="UTC")
    cmd = [str(binary), "--ignored", "--exact", CASE, "--test-threads=1", "--nocapture"]
    if leaks:
        cmd = ["/usr/bin/leaks", "--noContent", "--atExit", "--", *cmd]
    log = out / ("leaks.log" if leaks else "cycles.log")
    samples = []
    history = {}
    allocator = {}
    start = time.monotonic()
    with log.open("w", encoding="utf-8") as file, subprocess.Popen(
        cmd, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True
    ) as child:
        for line in child.stdout:
            file.write(line)
            file.flush()
            rows = re.search(r"terminal history (\d+)/(\d+)", line)
            if rows:
                history = dict(historyRows=int(rows[1]), historyLimit=int(rows[2]))
                continue
            usage = re.search(r"allocator blocks=(\d+) live=(\d+) reserved=(\d+)", line)
            if usage:
                allocator = dict(
                    blocks=int(usage[1]), liveBytes=int(usage[2]), reservedBytes=int(usage[3])
                )
                footprint = re.search(r"footprint=(\d+) peak=(\d+)", line)
                if footprint:
                    allocator.update(
                        footprintBytes=int(footprint[1]), peakBytes=int(footprint[2])
                    )
                # The allocator line follows its own checkpoint line.
                if samples:
                    samples[-1].update(allocator)
                allocator = {}
                continue
            checkpoint = re.search(r"terminals completed (\d+) cycles", line)
            if not checkpoint:
                continue
            rss = None
            if not leaks:
                result = subprocess.run(
                    ["ps", "-p", str(child.pid), "-o", "rss="],
                    capture_output=True,
                    text=True,
                )
                rss = int(result.stdout) if result.stdout.strip().isdigit() else None
            samples.append(
                dict(
                    cycle=int(checkpoint[1]),
                    rssKiB=rss,
                    seconds=round(time.monotonic() - start, 3),
                    **history,
                )
            )
            history = {}
        status = child.wait()
    if status:
        raise RuntimeError(f"cycle test failed, see {log}")
    if [s["cycle"] for s in samples] != list(range(10, rounds + 1, 10)):
        raise RuntimeError(f"missing checkpoints, see {log}")
    limit = env.get("NETCATTY_TERMINAL_TEST_SCROLLBACK")
    if limit and any(s.get("historyLimit") != int(limit) for s in samples):
        raise RuntimeError(f"missing or incorrect history limit, see {log}")
    if leaks and "0 leaks for 0 total leaked bytes" not in log.read_text(encoding="utf-8"):
        raise RuntimeError(f"leaks reported allocations, see {log}")
    return dict(test=CASE, rounds=rounds, leaks=leaks, samples=samples)


if __name__ == "__main__":
    binary = Path(os.environ.get("NETCATTY_TEST_BINARY") or sys.argv[1]).resolve(strict=True)
    out = Path(os.environ["NETCATTY_CYCLE_OUT"])
    out.mkdir(parents=True, exist_ok=True)
    rounds = int(os.environ.get("NETCATTY_TERMINAL_ROUNDS", "100"))
    soak = int(os.environ.get("NETCATTY_TERMINAL_SOAK_ROUNDS", rounds))
    report = dict(
        cycles=run(binary, out, soak, leaks=False),
        exitLeaks=run(binary, out, rounds, leaks=True),
    )
    (out / "terminal-cycles.json").write_text(
        json.dumps(report, indent=2, sort_keys=True) + "\n", encoding="utf-8"
    )
    for name in ("cycles", "exitLeaks"):
        print(name, [(s["cycle"], s["rssKiB"], s.get("liveBytes")) for s in report[name]["samples"]], flush=True)
