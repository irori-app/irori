"""Unit tests for Flathub release PR auto-merge automation."""

from __future__ import annotations

import importlib.util
import json
from pathlib import Path
import sys
import unittest

ROOT = Path(__file__).resolve().parent.parent
SCRIPT_PATH = ROOT / "packaging/flathub/auto_merge.py"

_SPEC = importlib.util.spec_from_file_location("flathub_auto_merge", SCRIPT_PATH)
assert _SPEC is not None and _SPEC.loader is not None
auto_merge = importlib.util.module_from_spec(_SPEC)
sys.modules[_SPEC.name] = auto_merge
_SPEC.loader.exec_module(auto_merge)

REPO = "flathub/app.irori.Irori"
HEAD_SHA = "6e667221313597a1bf699cf0180b478efd6e8dbf"
PR_URL = "https://github.com/flathub/app.irori.Irori/pull/3"


class FakeClock:
    def __init__(self) -> None:
        self.now = 0.0
        self.sleeps: list[float] = []

    def monotonic(self) -> float:
        return self.now

    def sleep(self, seconds: float) -> None:
        self.sleeps.append(seconds)
        self.now += seconds


class FakeGh:
    """Scripted `gh` command runner for deterministic offline tests."""

    def __init__(
        self,
        pr_responses: list[dict | Exception],
        status_responses: list[dict | Exception],
    ) -> None:
        self.pr_responses = list(pr_responses)
        self.status_responses = list(status_responses)
        self.merge_calls: list[list[str]] = []

    def __call__(self, args: list[str]) -> str:
        cmd = list(args)
        if cmd[:2] == ["pr", "view"]:
            item = self.pr_responses.pop(0) if len(self.pr_responses) > 1 else self.pr_responses[0]
            if isinstance(item, Exception):
                raise item
            return json.dumps(item)
        if cmd[:1] == ["api"]:
            item = (
                self.status_responses.pop(0)
                if len(self.status_responses) > 1
                else self.status_responses[0]
            )
            if isinstance(item, Exception):
                raise item
            return json.dumps(item)
        if cmd[:2] == ["pr", "merge"]:
            self.merge_calls.append(cmd)
            return ""
        raise AssertionError(f"Unexpected gh invocation: {cmd}")


def _open_pr(head_sha: str = HEAD_SHA, state: str = "OPEN") -> dict:
    return {"state": state, "headRefOid": head_sha, "url": PR_URL}


def _statuses(*items: tuple[str, str, str]) -> dict:
    return {
        "statuses": [
            {"context": ctx, "state": state, "description": desc, "target_url": ""}
            for ctx, state, desc in items
        ]
    }


class FlathubAutoMergeTests(unittest.TestCase):
    def test_waits_for_delayed_permissions_status_then_merges_atomically(self):
        clock = FakeClock()
        gh = FakeGh(
            pr_responses=[_open_pr()],
            status_responses=[
                # Immediately after PR creation: no statuses yet.
                _statuses(),
                # Flathub build enqueued / running.
                _statuses(("flathub/build", "pending", "Build in progress")),
                # Build turns green 6s before flathub/permissions is posted.
                _statuses(("flathub/build", "success", "Build ready")),
                # Permissions posted and accepted.
                _statuses(
                    ("flathub/permissions", "success", "Permissions accepted"),
                    ("flathub/build", "success", "Build ready"),
                ),
            ],
        )
        logs: list[str] = []

        outcome = auto_merge.wait_and_merge(
            repo=REPO,
            pr="3",
            head_sha=HEAD_SHA,
            poll_interval=30.0,
            timeout_seconds=600.0,
            permissions_grace_seconds=60.0,
            runner=gh,
            sleep=clock.sleep,
            monotonic=clock.monotonic,
            log=logs.append,
        )

        self.assertEqual(outcome, "merged")
        self.assertEqual(clock.sleeps, [30.0, 30.0, 10.0])
        self.assertEqual(
            gh.merge_calls,
            [
                [
                    "pr",
                    "merge",
                    "3",
                    "--repo",
                    REPO,
                    "--merge",
                    "--delete-branch",
                    "--match-head-commit",
                    HEAD_SHA,
                ]
            ],
        )

    def test_refuses_merge_if_permissions_never_appears_after_build_succeeds(self):
        clock = FakeClock()
        gh = FakeGh(
            pr_responses=[_open_pr()],
            status_responses=[_statuses(("flathub/build", "success", "Build ready"))],
        )

        with self.assertRaisesRegex(
            auto_merge.AutoMergeError, "flathub/permissions did not appear"
        ):
            auto_merge.wait_and_merge(
                repo=REPO,
                pr="3",
                head_sha=HEAD_SHA,
                poll_interval=30.0,
                timeout_seconds=600.0,
                permissions_grace_seconds=25.0,
                runner=gh,
                sleep=clock.sleep,
                monotonic=clock.monotonic,
                log=lambda _: None,
            )

        self.assertEqual(gh.merge_calls, [])

    def test_aborts_immediately_when_build_or_permissions_fails(self):
        for failing_status in (
            _statuses(("flathub/build", "failure", "Build failed")),
            _statuses(
                ("flathub/build", "success", "Build ready"),
                ("flathub/permissions", "failure", "Permissions rejected"),
            ),
            _statuses(("flathub/build", "error", "Infra error")),
        ):
            clock = FakeClock()
            gh = FakeGh(pr_responses=[_open_pr()], status_responses=[failing_status])
            with self.assertRaises(auto_merge.AutoMergeError):
                auto_merge.wait_and_merge(
                    repo=REPO,
                    pr="3",
                    head_sha=HEAD_SHA,
                    runner=gh,
                    sleep=clock.sleep,
                    monotonic=clock.monotonic,
                    log=lambda _: None,
                )
            self.assertEqual(gh.merge_calls, [])
            self.assertEqual(clock.sleeps, [])

    def test_times_out_when_permissions_awaits_manual_flathub_review(self):
        clock = FakeClock()
        gh = FakeGh(
            pr_responses=[_open_pr()],
            status_responses=[
                _statuses(
                    ("flathub/build", "success", "Build ready"),
                    ("flathub/permissions", "pending", "Awaiting reviewer"),
                )
            ],
        )

        with self.assertRaisesRegex(auto_merge.AutoMergeError, "Timed out"):
            auto_merge.wait_and_merge(
                repo=REPO,
                pr="3",
                head_sha=HEAD_SHA,
                poll_interval=30.0,
                timeout_seconds=75.0,
                runner=gh,
                sleep=clock.sleep,
                monotonic=clock.monotonic,
                log=lambda _: None,
            )

        self.assertEqual(gh.merge_calls, [])
        self.assertEqual(clock.sleeps, [30.0, 30.0, 15.0])

    def test_returns_already_merged_without_calling_merge(self):
        gh = FakeGh(
            pr_responses=[_open_pr(state="MERGED")],
            status_responses=[],
        )

        outcome = auto_merge.wait_and_merge(
            repo=REPO,
            pr="3",
            head_sha=HEAD_SHA,
            runner=gh,
            sleep=lambda _: None,
            monotonic=lambda: 0.0,
            log=lambda _: None,
        )

        self.assertEqual(outcome, "already_merged")
        self.assertEqual(gh.merge_calls, [])

    def test_refuses_merge_when_pr_closed_or_head_sha_drifted(self):
        for pr_resp, pattern in (
            (_open_pr(state="CLOSED"), "is CLOSED"),
            (_open_pr(head_sha="deadbeef" * 5), "head moved"),
        ):
            gh = FakeGh(pr_responses=[pr_resp], status_responses=[])
            with self.assertRaisesRegex(auto_merge.AutoMergeError, pattern):
                auto_merge.wait_and_merge(
                    repo=REPO,
                    pr="3",
                    head_sha=HEAD_SHA,
                    runner=gh,
                    sleep=lambda _: None,
                    monotonic=lambda: 0.0,
                    log=lambda _: None,
                )
            self.assertEqual(gh.merge_calls, [])

    def test_retries_transient_gh_query_errors_before_succeeding(self):
        clock = FakeClock()
        gh = FakeGh(
            pr_responses=[
                auto_merge.AutoMergeError("HTTP 502 Bad Gateway"),
                _open_pr(),
            ],
            status_responses=[
                _statuses(
                    ("flathub/build", "success", "Build ready"),
                    ("flathub/permissions", "success", "Permissions accepted"),
                )
            ],
        )

        outcome = auto_merge.wait_and_merge(
            repo=REPO,
            pr="3",
            head_sha=HEAD_SHA,
            poll_interval=15.0,
            timeout_seconds=120.0,
            runner=gh,
            sleep=clock.sleep,
            monotonic=clock.monotonic,
            log=lambda _: None,
        )

        self.assertEqual(outcome, "merged")
        self.assertEqual(clock.sleeps, [15.0])
        self.assertEqual(len(gh.merge_calls), 1)

    def test_publish_workflow_wires_flathub_auto_merge_safely(self):
        workflow = (ROOT / ".github/workflows/publish.yml").read_text(encoding="utf-8")
        self.assertIn("cp packaging/flathub/auto_merge.py manifests/flathub-auto-merge.py", workflow)
        self.assertIn("timeout-minutes: 120", workflow)
        self.assertIn("vars.PUBLISH_FLATHUB_AUTO_MERGE == 'true'", workflow)
        self.assertIn("python3 manifests/flathub-auto-merge.py", workflow)
        self.assertIn('PR_NUMBER: ${{ steps.pr.outputs.pr_number }}', workflow)
        self.assertIn('HEAD_SHA: ${{ steps.pr.outputs.head_sha }}', workflow)


if __name__ == "__main__":
    unittest.main()
