"""Daily maintenance for the private Netcatty compiler cache."""
from datetime import datetime
import io
import json
import math
import os
import re
import subprocess
import time
import zipfile

from r2_cache import BUCKET, OBJECT

DAY = 86400
GB = 10**9
INDEX = "_maintenance/usage.json"


def limits():
    # Actions supplies an empty string when a repository variable is unset.
    high = int(os.getenv("SCCACHE_MAX_GB") or 20)
    low = int(os.getenv("SCCACHE_TRIM_TO_GB") or 17)
    days = int(os.getenv("SCCACHE_TTL_DAYS") or 30)
    if not 0 < low < high or days <= 0:
        raise ValueError("Require 0 < SCCACHE_TRIM_TO_GB < SCCACHE_MAX_GB and SCCACHE_TTL_DAYS > 0")
    return high, low, days


def github(path):
    return subprocess.check_output(["gh", "api", f"repos/{os.environ['GITHUB_REPOSITORY']}/actions/{path}"])


def reports(since):
    # GitHub lists newest artifacts first. Overlap the previous scan so an
    # upload finishing as we paginate isn't lost. Artifact IDs deduplicate it.
    page = 1
    while True:
        batch = json.loads(github(f"artifacts?per_page=100&page={page}"))["artifacts"]
        for item in batch:
            created = int(datetime.fromisoformat(item["created_at"]).timestamp())
            if created < since:
                continue
            run = item["workflow_run"]
            if (item["expired"] or not item["name"].startswith("sccache-usage-")
                    or run["head_repository_id"] != run["repository_id"]):
                continue
            # Read one data file in memory. Never unpack or execute PR content.
            with zipfile.ZipFile(io.BytesIO(github(f"artifacts/{item['id']}/zip"))) as archive:
                info = archive.getinfo("sccache-usage.json")
                if info.file_size > 4_000_000:
                    raise ValueError("Oversize access report")
                yield str(item["id"]), created, json.loads(archive.read(info))
        if len(batch) < 100 or created < since:
            break
        page += 1


def merge(state, events, now):
    used = state.setdefault("used", {})
    requests = state.setdefault("requests", {})
    for uid, created, data in events:
        if uid in requests:
            continue
        if data["hits"] and not data["used"]:
            raise ValueError("Cache hits without object names. Check the sccache log format.")
        for digest, timestamp in data["used"].items():
            if re.fullmatch("[0-9a-f]{64}", digest):
                used[digest] = max(used.get(digest, 0), min(int(timestamp), created))
        requests[uid] = [created, int(data["reads"]), int(data["writes"])]
    state["requests"] = {k: v for k, v in requests.items() if v[0] >= now - 30 * DAY}
    state["through"] = now


def plan(objects, used, now, policy=None):
    high, low, days = policy or limits()
    total = sum(o["Size"] for o in objects)
    ranked = []
    for obj in objects:
        key = obj["Key"]
        if OBJECT.fullmatch(key):
            written = obj["LastModified"].timestamp()
            last = max(written, used.get(key.rsplit("/", 1)[1], 0))
            ranked.append((last, key, obj["Size"]))
    target = low * GB if total > high * GB else high * GB
    delete = []
    for last, key, size in sorted(ranked):
        if last > now - days * DAY and total <= target:
            break
        delete.append(key)
        total -= size
    return delete


def inventory(s3):
    pages = s3.get_paginator("list_objects_v2").paginate(Bucket=BUCKET)
    return [item for page in pages for item in page.get("Contents", [])]


def building():
    runs = json.loads(github("runs?status=in_progress&per_page=100"))["workflow_runs"]
    return any(r["path"] in (".github/workflows/build.yml", ".github/workflows/test.yml")
               and r["head_repository"]["id"] == r["repository"]["id"] for r in runs)


def costs(size, reads, writes):
    # Project the current footprint over a month, using the higher 2027 rate.
    return (max(0, math.ceil(size / GB) - 10) * 0.0185
            + max(0, math.ceil(writes / 1_000_000) - 1) * 4.50
            + max(0, math.ceil(reads / 1_000_000) - 10) * 0.36)


def maintain(s3, preview):
    high, low, days = policy = limits()
    now = int(time.time())
    objects = inventory(s3)
    before = sum(o["Size"] for o in objects)
    state = {}
    if any(o["Key"] == INDEX for o in objects):
        state = json.load(s3.get_object(Bucket=BUCKET, Key=INDEX)["Body"])
    # A running build may have read an old object but not uploaded its report
    # yet. Keep compiling uninterrupted and defer eviction to the next sweep.
    active = building()
    merge(state, reports(state.get("through", now - 30 * DAY) - 3600), now)
    keys = [] if active else plan(objects, state["used"], now, policy)
    if not preview:
        live = {o["Key"].rsplit("/", 1)[1] for o in objects if OBJECT.fullmatch(o["Key"])}
        state["used"] = {k: t for k, t in state["used"].items() if k in live}
        s3.put_object(Bucket=BUCKET, Key=INDEX, Body=json.dumps(state, separators=(",", ":")).encode())
        for i in range(0, len(keys), 1000):
            result = s3.delete_objects(Bucket=BUCKET, Delete={
                "Objects": [{"Key": key} for key in keys[i:i + 1000]], "Quiet": True})
            if result.get("Errors"):
                raise RuntimeError("R2 did not delete all selected objects")
    sizes = {o["Key"]: o["Size"] for o in objects}
    freed = sum(sizes[key] for key in keys)
    if preview:
        after = before - freed
    else:
        remaining = inventory(s3)
        after = sum(o["Size"] for o in remaining)
        if set(keys).intersection(o["Key"] for o in remaining):
            raise RuntimeError("Selected cache entries still present after deletion")
    reads = sum(v[1] for v in state["requests"].values())
    writes = sum(v[2] for v in state["requests"].values())
    return "\n\n".join([
        "## Netcatty R2 cache" + (" (preview only)" if preview else ""),
        f"Policy: above {high} GB trim to {low} GB · expire after {days} idle days",
        "Build in progress. Deletion deferred." if active else "",
        f"Storage: {before / GB:.6f} → {after / GB:.6f} GB",
        f"Objects {'to delete' if preview else 'deleted'}: {len(keys)} · space reclaimed: {freed:,} bytes",
        f"Reported operations (last 30 days): ~{reads:,} reads / ~{writes:,} writes",
        f"Estimated monthly cost: ${costs(after, reads, writes):.2f} at current size and reported usage.",
        "Storage limits do not cap requests. Assumes the whole account free tier is available "
        "(10 GB, 1M writes, 10M reads). Excludes maintenance, retries and other projects.",
    ])


if __name__ == "__main__":
    import boto3

    client = boto3.client("s3", endpoint_url=os.environ["SCCACHE_ENDPOINT"], region_name="auto")
    message = maintain(client, os.environ.get("PREVIEW") != "false")
    print(message)
    with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as out:
        print(message, file=out)
