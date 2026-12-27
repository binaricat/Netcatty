import os
from pathlib import Path
import subprocess
import unittest
from unittest.mock import patch

import retry_release as retry


class RetryTest(unittest.TestCase):
    def setUp(self):
        self.sha = "c" * 40
        self.run = dict(event="push", path=".github/workflows/build.yml", actor={"login": "binaricat"},
                        head_repository={"full_name": retry.REPO}, conclusion="failure", run_attempt=1,
                        head_branch="v2.0.0", head_sha=self.sha)
        self.jobs = [dict(name=name, conclusion="success") for name in retry.REQUIRED]
        self.jobs.append(dict(name="publish", conclusion="failure", steps=[
            dict(name="Check packages and prepare release notes", conclusion="success")]))
        self.api = {"actions/runs/123": self.run, "git/ref/tags/v2.0.0": {"object": {"sha": self.sha}},
                    "actions/runs/123/jobs?per_page=100": {"jobs": self.jobs}}

    def test_verified_run(self):
        with patch.object(retry, "api", self.api.__getitem__):
            self.assertEqual(retry.validate("123"), ("v2.0.0", self.sha))

    def test_wrong_source_or_incomplete_run(self):
        with patch.object(retry, "api", self.api.__getitem__):
            for change in (dict(event="pull_request"), dict(event="workflow_dispatch"),
                           dict(path="other"), dict(actor={"login": "other"}), dict(run_attempt=2),
                           dict(head_branch="main"), dict(head_sha="a" * 40), dict(conclusion=None)):
                with patch.dict(self.run, change), self.assertRaises(ValueError):
                    retry.validate("123")
            with self.assertRaises(ValueError):
                retry.validate("123/jobs")
            for job in [*self.jobs, self.jobs[-1]["steps"][0]]:
                with patch.dict(job, conclusion="skipped"), self.assertRaises(ValueError):
                    retry.validate("123")

    def test_publish_guard(self):
        # Run only the preflight with read-only fixtures, never the upload.
        script = Path(__file__).with_name("publish.sh").read_text().split("(cd release")[0]
        fixture = """
git() { echo "$RETRY_SHA"; }
gh() {
  case "$2" in
    */git/ref/tags/*) echo "$TIP" ;;
    */compare/*) echo "$RELATION" ;;
    */releases/latest) echo "$LATEST" ;;
    *) exit 1 ;;
  esac
}
"""
        env = dict(os.environ, GITHUB_ACTOR="binaricat", GITHUB_REPOSITORY=retry.REPO,
                   GITHUB_EVENT_NAME="workflow_dispatch", GITHUB_REF="refs/heads/main",
                   RETRY_SHA=self.sha, RETRY_TAG="v2.0.0", TIP=self.sha, LATEST="v1.2.4", RELATION="ahead")
        for change, accepted in [({}, True), (dict(RELATION="identical"), True),
                                 (dict(RELATION="diverged"), False), (dict(TIP="x"), False),
                                 (dict(LATEST="v2.0.0"), False), (dict(LATEST="v10.0.0"), False),
                                 (dict(GITHUB_EVENT_NAME="push", GITHUB_REF="refs/tags/v2.0.0",
                                       GITHUB_SHA=self.sha, GITHUB_REF_NAME="v2.0.0"), True)]:
            result = subprocess.run(["bash", "-c", fixture + script], env=env | change, capture_output=True)
            self.assertEqual(result.returncode == 0, accepted, (change, result.stderr))
