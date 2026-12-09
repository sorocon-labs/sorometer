#!/usr/bin/env python3
"""Unit tests for scripts/cost_history.py and .github/workflows/cost-history.yml (#63)."""
import json
import sys
import tempfile
import unittest
from pathlib import Path

import yaml

REPO_ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO_ROOT / "scripts"))
import cost_history  # noqa: E402


def sample_report(inc_inst: int, inc_fee: int, reset_inst: int, reset_fee: int) -> dict:
    return {
        "version": 1,
        "measurements": [
            {
                "name": "increment",
                "outcome": {"status": "ok"},
                "resources": {"instructions": inc_inst},
                "fee": {"total": inc_fee},
            },
            {
                "name": "reset",
                "outcome": {"status": "ok"},
                "resources": {"instructions": reset_inst},
                "fee": {"total": reset_fee},
            },
            {
                "name": "broken_call",
                "outcome": {"status": "error", "message": "trap"},
                "resources": {"instructions": 0},
                "fee": {"total": 0},
            },
        ],
    }


class TestCostHistory(unittest.TestCase):
    def test_append_and_deduplicate_by_commit(self):
        h = []
        h = cost_history.append_report(h, sample_report(1000, 10, 500, 5), "aaaaaaa111111", "2026-12-01T00:00:00Z")
        h = cost_history.append_report(h, sample_report(1200, 12, 450, 4), "bbbbbbb222222", "2026-12-02T00:00:00Z")
        # Re-running the same commit replaces rather than duplicating
        h = cost_history.append_report(h, sample_report(1250, 13, 450, 4), "bbbbbbb222222", "2026-12-02T01:00:00Z")
        self.assertEqual(len(h), 2)
        self.assertEqual(h[1]["calls"]["increment"]["instructions"], 1250)
        self.assertNotIn("broken_call", h[1]["calls"])

    def test_render_html_includes_one_polyline_per_call_for_both_metrics(self):
        h = []
        h = cost_history.append_report(h, sample_report(1000, 10, 500, 5), "1111111", "2026-12-01T00:00:00Z")
        h = cost_history.append_report(h, sample_report(1500, 15, 600, 6), "2222222", "2026-12-02T00:00:00Z")
        page = cost_history.render_html(h)
        self.assertIn("CPU Instructions per Call", page)
        self.assertIn("Estimated Fee per Call (stroops)", page)
        self.assertEqual(page.count('data-call="increment"'), 2)
        self.assertEqual(page.count('data-call="reset"'), 2)
        self.assertIn("2222222", page)

    def test_cli_round_trip(self):
        with tempfile.TemporaryDirectory() as tmp:
            p = Path(tmp)
            rep = p / "report.json"
            hist = p / "history.json"
            out = p / "index.html"
            rep.write_text(json.dumps(sample_report(2000, 20, 800, 8)), encoding="utf-8")
            old_argv = sys.argv
            try:
                sys.argv = [
                    "cost_history.py",
                    "--report", str(rep),
                    "--history", str(hist),
                    "--out-html", str(out),
                    "--commit", "abcdef1234567890",
                    "--timestamp", "2026-12-09T00:00:00Z",
                ]
                cost_history.main()
            finally:
                sys.argv = old_argv
            saved = json.loads(hist.read_text(encoding="utf-8"))
            self.assertEqual(len(saved), 1)
            self.assertTrue(out.exists())
            self.assertIn("sorometer Cost History", out.read_text(encoding="utf-8"))

    def test_workflow_yaml_triggers_on_main_and_publishes_gh_pages(self):
        wf = REPO_ROOT / ".github" / "workflows" / "cost-history.yml"
        data = yaml.safe_load(wf.read_text(encoding="utf-8"))
        on_cfg = data.get("on") or data.get(True)
        self.assertIn("main", on_cfg["push"]["branches"])
        self.assertIn("gh-pages", wf.read_text(encoding="utf-8"))


if __name__ == "__main__":
    unittest.main(verbosity=2)
