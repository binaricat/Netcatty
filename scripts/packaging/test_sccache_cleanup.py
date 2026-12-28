from datetime import datetime, timezone
from unittest.mock import Mock, patch
import io
import json
import unittest
import zipfile

import r2_cache
import sccache_cleanup as gc

NOW = 1_800_000_000


def item(char, days, size=gc.GB):
    key = "/".join([char] * 3 + [char * 64])
    return dict(Key=key, Size=size, LastModified=datetime.fromtimestamp(NOW - days * gc.DAY, timezone.utc))


def event(used):
    return dict(used=used, hits=len(used), reads=len(used) + 1, writes=1)


class RetentionTests(unittest.TestCase):
    def test_hot_old_object_survives_and_fresh_unread_starts_at_write(self):
        objects = [item("a", 120), item("b", 14), item("c", 13), item("d", 0)]
        used = {"a" * 64: NOW - 1, "b" * 64: NOW - 15 * gc.DAY, "d" * 64: 1}
        self.assertEqual(gc.plan(objects, used, NOW), [objects[1]["Key"]])
        self.assertEqual(gc.plan(objects, used, NOW + gc.DAY), [o["Key"] for o in objects[1:3]])

    def test_capacity_uses_latest_hit_not_creation(self):
        objects = [item("a", 80, 4 * gc.GB), item("b", 3), item("c", 2), item("d", 1, 3 * gc.GB)]
        used = {"a" * 64: NOW}
        self.assertFalse(gc.plan(objects[:3] + [item("d", 1, 2 * gc.GB)], used, NOW))
        self.assertEqual(gc.plan(objects, used, NOW), [o["Key"] for o in objects[1:3]])

    def test_does_not_remove_non_cache_keys(self):
        old = item("b", 50)
        for key in [".sccache_check", gc.INDEX, "other/" + old["Key"], "f/f/f/" + "a" * 64]:
            self.assertFalse(gc.plan([dict(old, Key=key)], {}, NOW))

    def test_duplicate_and_out_of_order_builds(self):
        one = ("1", NOW, event({"a" * 64: NOW - 2}))
        two = ("2", NOW, event({"a" * 64: NOW - 10, "b" * 64: NOW - 3}))
        state = {}
        gc.merge(state, [one, two, one], NOW)
        self.assertEqual(state["used"], {"a" * 64: NOW - 2, "b" * 64: NOW - 3})
        self.assertEqual(len(state["requests"]), 2)

    def test_read_finished_only_and_latest_hit_wins(self):
        def line(key, sec, status):
            return (f"[2026-12-01T12:00:{sec}Z DEBUG opendal::services] service=s3 "
                    f"name=netcatty-sccache path={key} range=0- read=56 size=0: read {status}\n")
        key = item("a", 1)["Key"]
        lines = [line(key, 11, "finished"), line(item("b", 2)["Key"], 12, "failed"),
                 line(key, 13, "finished"), line(".sccache_check", 14, "finished")]
        data = r2_cache.observations(lines, "Cache hits 2\nCache misses 1\nCompilations 1\n")
        self.assertEqual(data["used"], {"a" * 64: int(datetime.fromisoformat("2026-12-01T12:00:13Z").timestamp())})
        self.assertIn("66.7%", r2_cache.summary(data))

    def test_only_reads_same_repo_json_reports(self):
        buf = io.BytesIO()
        with zipfile.ZipFile(buf, "w") as archive:
            archive.writestr("sccache-usage.json", json.dumps(event({})))
        row = dict(name="sccache-usage-linux-1", id=42, created_at="2026-12-01T12:00:00Z",
                   expired=False, workflow_run=dict(head_repository_id=2, repository_id=2))
        fork = dict(row, id=43, workflow_run=dict(head_repository_id=3, repository_id=2))
        with patch.object(gc, "github", side_effect=[json.dumps({"artifacts": [row, fork]}), buf.getvalue()]):
            self.assertEqual([uid for uid, _, _ in gc.reports(0)], ["42"])

    def test_request_costs_are_independent_of_size(self):
        self.assertEqual(gc.costs(8 * gc.GB, 10_000_000, 1_000_000), 0)
        self.assertAlmostEqual(gc.costs(7 * gc.GB, 10_000_001, 1_000_001), 4.86)

    @patch.object(gc, "reports", return_value=[])
    @patch.object(gc, "building", return_value=False)
    @patch.object(gc.time, "time", return_value=NOW)
    def test_sweep_scopes_deletes_and_defers_for_builds(self, clock, active, reports):
        old, new = item("a", 15), item("b", 2)
        s3 = Mock()
        with patch.object(gc, "inventory", return_value=[old, new]) as inventory:
            self.assertIn("to delete: 1", gc.maintain(s3, preview=True))
            s3.put_object.assert_not_called()
            active.return_value = True
            self.assertIn("deferred", gc.maintain(s3, preview=False))
            s3.delete_objects.assert_not_called()
            active.return_value = False
            inventory.side_effect = [[old, new], [new]]
            s3.delete_objects.return_value = {}
            self.assertIn("deleted: 1", gc.maintain(s3, preview=False))
            s3.delete_objects.assert_called_once_with(Bucket="netcatty-sccache", Delete={
                "Objects": [{"Key": old["Key"]}], "Quiet": True})
