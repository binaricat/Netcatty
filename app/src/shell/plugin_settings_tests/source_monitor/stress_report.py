"""Summarize a complete Monitor replay without sampling another process."""

from pathlib import Path
import argparse
import json
import statistics


# Pinned V1 monitorEngine.ts caps each active host's history at 1,200.
# A total request count alone cannot prove the plugin kept every point.
HISTORY_LIMIT = 1200
MEMORY_METRICS = ("footprint", "allocated", "blocks", "reserved")


def trends(samples, window):
    result = {}
    for metric in MEMORY_METRICS:
        values = [r[metric] for r in samples]
        slope = statistics.linear_regression(range(len(values)), values).slope if len(values) > 1 else 0
        result[metric] = {
            "firstMedian": statistics.median(values[:window]),
            "lastMedian": statistics.median(values[-window:]),
            "min": min(values),
            "max": max(values),
            "perRound": round(slope, 2),
        }
    return result


def summarize(folder, expected=None):
    log = (folder / "native.log").read_text()
    if "test result: ok. 1 passed" not in log:
        raise ValueError("Native test did not pass")
    rows = [json.loads(line.partition("monitor_sample ")[2])
            for line in log.splitlines() if "monitor_sample " in line]
    if not rows:
        raise ValueError("No native memory samples")
    if any(r["phase"] not in ("continuous", "closed") for r in rows):
        raise ValueError("Unexpected phase in Monitor SSH samples")
    if expected is not None:
        actual = {phase: sum(r["phase"] == phase for r in rows)
                  for phase in ("closed", "continuous")}
        if actual != expected:
            raise ValueError(f"Wrong number of samples: {actual} instead of {expected}")
    result = {}
    for phase in sorted(set(r["phase"] for r in rows)):
        samples = [r for r in rows if r["phase"] == phase]
        n = len(samples)
        if [r["round"] for r in samples] != list(range(1, n + 1)):
            raise ValueError("Missing or duplicate rounds")
        resources = ["leases", "pending", "live"]
        if phase == "closed":
            resources += ["nodes", "strokes", "idle", "transports"]
        notifications = "notifications" in samples[0]
        if expected is not None and not notifications:
            raise ValueError("Missing listener counts; recompile the GPUI test binary")
        previous = [0, 0, 0]
        for r in samples:
            if len(r["requests"]) != 3 or any(a >= b for a, b in zip(previous, r["requests"])):
                raise ValueError(f'No fresh sample at {phase} round {r["round"]}: {r}')
            previous = r["requests"]
            if phase == "continuous":
                if r["nodes"] <= 0 or r["strokes"] < 5 * 2:
                    raise ValueError(f'No chart at round {r["round"]}')
                if r["transports"] != 3 or r["idle"] != 3:
                    raise ValueError(f'Expected one idle connection per host at round {r["round"]}')
            if notifications and r["notifications"] != int(phase == "continuous"):
                raise ValueError(f'Wrong listener count at {phase} round {r["round"]}: {r}')
            if any(r[key] for key in resources):
                raise ValueError(f'Unexpected resource at {phase} round {r["round"]}: {r}')
        warmup = min(20, n // 5)
        window = min(10, max(1, (n - warmup) // 2))
        report = {
            "rounds": n,
            "warmup": warmup,
            "medianWindow": window,
            "requests": samples[-1]["requests"],
            "peakBytes": max(r["peak"] for r in samples),
            "max": {key: max(r[key] for r in samples) for key in
                    ("nodes", "strokes", "leases", "pending", "live", "idle", "transports")},
        }
        if notifications:
            report["max"]["notifications"] = max(r["notifications"] for r in samples)
        report.update(trends(samples[warmup:], window))
        # Report the later trend separately. The early slope includes all
        # intentional history growth. Never declare a pass from either slope.
        if phase == "continuous" and n >= HISTORY_LIMIT + 2:
            late = samples[HISTORY_LIMIT:]
            size = min(60, len(late) // 2)
            report["afterHistoryLimit"] = {
                "firstRound": late[0]["round"],
                "lastRound": late[-1]["round"],
                "medianWindow": size,
                **trends(late, size),
            }
        result[phase] = report
    delayed = max(1, result.get("closed", {}).get("rounds", 0))
    for host in ("Alpha", "Bravo", "Charlie"):
        events = (folder / f"{host}.events").read_text().splitlines()
        count = delayed if host == "Bravo" else 0
        if "denied" in events or any(events.count(marker) != count for marker in ("waiting", "late")):
            raise ValueError(f"Unexpected command or delayed response count on {host}")
    encoded = json.dumps(result, indent=2)
    (folder / "stress.json").write_text(encoded + "\n")
    print(encoded)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("folder", type=Path)
    summarize(cli.parse_args().folder)
