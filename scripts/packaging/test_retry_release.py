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
            next(job for job in self.jobs if job["name"] == "legacy-mac-metadata")["conclusion"] = "skipped"
            with self.assertRaises(ValueError):
                retry.validate("123")
            self.run["head_branch"] = "v2.0.1-rc.1"
            self.api["git/ref/tags/v2.0.1-rc.1"] = {"object": {"sha": self.sha}}
            self.assertEqual(retry.validate("123"), ("v2.0.1-rc.1", self.sha))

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

    def test_invalid_tags(self):
        for tag in ("v02.0.1", "v2.0.1-rc.0", "v2.0.1-rc.01", "v2.0.1-rc.256",
                    "v2.0.1-beta.1", "v2.0.1-rc.1+build", "v2.0.1-rc.1/other", "2.0.1"):
            with self.subTest(tag=tag), self.assertRaises(ValueError):
                retry.parse_tag(tag)
