"""Allow publication retries only for a verified official tag build."""
import json
import os
import re
import subprocess
from release import parse_tag

REPO = "binaricat/Netcatty"
REQUIRED = {
    "select-targets", "release-tests / lint-and-test", "legacy-mac-metadata",
    "package-darwin-arm64", "package-darwin-x64", "package-linux-arm64",
    "package-linux-x64", "package-win32-x64",
}


def api(path):
    return json.loads(subprocess.check_output(["gh", "api", f"repos/{REPO}/{path}"]))


def validate(run_id):
    if not re.fullmatch(r"[1-9][0-9]*", run_id):
        raise ValueError("Expected a numeric workflow run ID")
    path = f"actions/runs/{run_id}"
    run = api(path)
    tag, sha = run["head_branch"], run["head_sha"]
    _, rc = parse_tag(tag)
    if not (run["event"] == "push" and run["path"] == ".github/workflows/build.yml"
            and run["actor"]["login"] == "binaricat" and run["head_repository"]["full_name"] == REPO
            and run["conclusion"] == "failure" and run["run_attempt"] == 1
            and re.fullmatch("[a-f0-9]{40}", sha)
            and api(f"git/ref/tags/{tag}")["object"]["sha"] == sha):
        raise ValueError("Expected the failed original run of an unchanged official release tag")
    jobs = {job["name"]: job for job in api(f"{path}/jobs?per_page=100")["jobs"]}
    required = REQUIRED - {"legacy-mac-metadata"} if rc else REQUIRED
    if any(jobs.get(name, {}).get("conclusion") != "success" for name in required):
        raise ValueError("Missing a successful package, metadata or test job")
    publish = jobs.get("publish", {})
    if publish.get("conclusion") != "failure" or not any(
        step["name"] == "Check packages and prepare release notes" and step["conclusion"] == "success"
        for step in publish.get("steps", [])
    ):
        raise ValueError("Only a failure after package verification can be retried")
    return tag, sha


if __name__ == "__main__":
    tag, sha = validate(os.environ["RUN_ID"])
    with open(os.environ["GITHUB_OUTPUT"], "a") as output:
        print(f"tag={tag}\nsha={sha}", file=output)
