"""Exercise the Monitor report without starting SSH or opening a window."""

from contextlib import redirect_stdout
import io
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from stress_report import HISTORY_LIMIT, summarize


def sample(n, phase="continuous"):
    active = phase == "continuous"
    return dict(phase=phase, round=n, requests=[n] * 3, notifications=int(active),
                leases=0, pending=0, live=0, nodes=532 if active else 0,
                strokes=25 if active else 0, idle=3 if active else 0,
                transports=3 if active else 0, allocated=min(n, HISTORY_LIMIT),
                blocks=100, footprint=n, peak=n, reserved=4096)


class StressReportTest(unittest.TestCase):
    def report(self, rows):
        with TemporaryDirectory() as folder, redirect_stdout(io.StringIO()):
            root = Path(folder)
            for host in ("Alpha", "Bravo", "Charlie"):
                (root / f"{host}.events").write_text("waiting\nlate\n" if host == "Bravo" else "")
            log = "".join("monitor_sample " + json.dumps(row) + "\n" for row in rows)
            (root / "native.log").write_text(log + "test result: ok. 1 passed\n")
            summarize(root, {phase: sum(row["phase"] == phase for row in rows)
                             for phase in ("closed", "continuous")})
            return json.loads((root / "stress.json").read_text())

    def test_late_trend_needs_two_samples_after_limit(self):
        rows = [sample(n) for n in range(1, HISTORY_LIMIT + 3)]
        for count in (HISTORY_LIMIT, HISTORY_LIMIT + 1):
            self.assertNotIn("afterHistoryLimit", self.report(rows[:count])["continuous"])
        late = self.report(rows)["continuous"]["afterHistoryLimit"]
        self.assertEqual(late["firstRound"], HISTORY_LIMIT + 1)
        self.assertEqual(late["medianWindow"], 1)

    def test_separate_plateau_from_continued_growth(self):
        rows = [sample(n) for n in range(1, HISTORY_LIMIT + 301)]
        report = self.report(rows)["continuous"]
        self.assertGreater(report["allocated"]["perRound"], 0)
        late = report["afterHistoryLimit"]
        self.assertEqual(late["allocated"]["perRound"], 0)
        self.assertEqual(late["footprint"]["perRound"], 1)
        self.assertEqual(late["footprint"]["firstMedian"], HISTORY_LIMIT + 30.5)
        self.assertEqual(late["footprint"]["lastMedian"], HISTORY_LIMIT + 270.5)

    def test_stale_or_incomplete_refreshes_are_not_evidence(self):
        for second in (sample(1), sample(3), dict(sample(2), requests=[2, 1, 2])):
            with self.assertRaises(ValueError):
                self.report([sample(1), second])

    def test_only_drawn_frames_with_three_idle_hosts_are_comparable(self):
        for change in (dict(strokes=9), dict(nodes=0), dict(idle=1), dict(transports=4),
                       dict(transports=2, idle=2)):
            with self.subTest(change=change), self.assertRaises(ValueError):
                self.report([sample(1), dict(sample(2), **change)])

    def test_reject_unrelated_window_control(self):
        with self.assertRaises(ValueError):
            self.report([sample(1, "empty")])

    def test_close_requires_all_resources_to_be_released(self):
        closed = sample(1, "closed")
        report = self.report([closed])["closed"]
        self.assertFalse(any(report["max"].values()))
        for resource in report["max"]:
            with self.subTest(resource=resource), self.assertRaises(ValueError):
                self.report([{**closed, resource: 1}])


if __name__ == "__main__":
    unittest.main()
