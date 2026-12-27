import importlib.util
import pathlib
import unittest

spec = importlib.util.spec_from_file_location("notary_submit", pathlib.Path(__file__).with_name("notary-submit.py"))
notary = importlib.util.module_from_spec(spec)
spec.loader.exec_module(notary)
SID = "12345678-1234-4abc-8def-123456789abc"


class TestNotary(unittest.TestCase):
    def execute(self, statuses, seconds=1800):
        now = [0]
        self.requests = []
        responses = iter(statuses)
        def request(args, timeout):
            self.requests.append(args)
            response = next(responses)
            if isinstance(response, Exception):
                raise response
            return response
        return notary.notarize("signed.zip", request, wait_seconds=seconds,
                              clock=lambda: now[0], sleep=lambda n: now.__setitem__(0, now[0]+n))

    def test_real_offline_error_resumes_original_submission(self):
        self.assertTrue(notary.transient('Error Domain=NSURLErrorDomain Code=-1009 "The Internet connection appears to be offline."'))
        self.assertFalse(notary.transient('HTTPError(statusCode: 401, error: Unauthorized)'))
        statuses = [{"id": SID}, {"id": SID, "status": "In Progress"},
                    notary.TransientNotaryError("offline"), {"id": SID, "status": "Accepted"}]
        self.assertEqual(self.execute(statuses), SID)
        self.assertEqual(self.requests, [["submit", "signed.zip", "--no-wait"]] + [["info", SID]]*3)

    def test_rejected_stops(self):
        with self.assertRaisesRegex(notary.NotaryError, "Invalid"):
            self.execute([{"id": SID}, {"id": SID, "status": "Invalid"}])

    def test_mismatch_never_accepts(self):
        with self.assertRaisesRegex(notary.NotaryError, "wrong submission"):
            self.execute([{"id": SID}, {"id": "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa", "status": "Accepted"}])

    def test_network_retries_bounded(self):
        with self.assertRaisesRegex(notary.NotaryError, "unavailable"):
            self.execute([{"id": SID}]+[notary.TransientNotaryError("offline")]*6)
        self.assertEqual(len(self.requests), 7)

    def test_pending_timeout(self):
        with self.assertRaisesRegex(notary.NotaryError, "Timed out"):
            self.execute([{"id": SID}, {"id": SID, "status": "In Progress"}], seconds=5)

    def test_failed_submission_not_retried(self):
        with self.assertRaises(notary.TransientNotaryError):
            self.execute([notary.TransientNotaryError("offline")])
        self.assertEqual(self.requests, [["submit", "signed.zip", "--no-wait"]])


if __name__ == "__main__":
    unittest.main()
