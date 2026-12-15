import unittest

from terminal_smoke import check_requests


class TerminalEvidenceTests(unittest.TestCase):
    def setUp(self):
        self.calls = ["fixture/chat-v2"] * 3
        self.rows = []
        for i, outcome in enumerate(("client_cancelled", "upstream_error", "completed")):
            request = {"requestId": str(i), "attemptCount": 1}
            self.rows.append(dict(request, phase="intent", outcome="forwarding"))
            if i != 1:
                self.rows.append(dict(request, phase="result", outcome="forwarded"))
            self.rows.append(dict(request, phase="result", outcome=outcome))

    def test_single_attempts_with_one_disconnected_stream(self):
        self.assertEqual(check_requests(self.rows, self.calls, [1]),
                         ["client_cancelled", "upstream_error", "completed"])

    def test_rejects_replay_and_missing_disconnect(self):
        for calls, closed in [(self.calls * 2, [1]), (self.calls, []), (self.calls, [2])]:
            with self.assertRaises(ValueError):
                check_requests(self.rows, calls, closed)
        self.rows[-1]["attemptCount"] = 2
        with self.assertRaises(ValueError):
            check_requests(self.rows, self.calls, [1])

    def test_rejects_incomplete_or_misattributed_results(self):
        with self.assertRaises(ValueError):
            check_requests(self.rows[:2] + self.rows[3:], self.calls, [1])
        self.rows[2]["requestId"] = self.rows[-1]["requestId"]
        with self.assertRaises(ValueError):
            check_requests(self.rows, self.calls, [1])
