#!/usr/bin/env python3
"""Wait for Flathub PR checks and merge once build and permissions pass.

Flathub disables GitHub auto-merge on app repositories (`allow_auto_merge:
false`) and posts `flathub/permissions` several seconds after `flathub/build`
transitions to `success`. This helper polls both commit statuses explicitly,
verifies the PR head commit has not drifted, and merges atomically with
`gh pr merge --match-head-commit`.
"""

from __future__ import annotations

import argparse
from collections.abc import Callable, Sequence
from dataclasses import dataclass
import json
import subprocess
import sys
import time

REQUIRED_CONTEXTS = ("flathub/build", "flathub/permissions")
BUILD_CONTEXT = "flathub/build"
PERMISSIONS_CONTEXT = "flathub/permissions"
FAILURE_STATES = frozenset({"failure", "error"})
PERMISSIONS_POLL_INTERVAL = 10.0


class AutoMergeError(RuntimeError):
    """Raised when a Flathub PR cannot be safely auto-merged."""


@dataclass(frozen=True)
class ContextStatus:
    state: str
    description: str = ""
    target_url: str = ""


@dataclass(frozen=True)
class PullRequestInfo:
    state: str
    head_sha: str
    url: str = ""


CommandRunner = Callable[[Sequence[str]], str]


def run_gh(args: Sequence[str]) -> str:
    """Execute a `gh` command and return stdout, raising AutoMergeError on failure."""
    cmd = ["gh", *args]
    try:
        completed = subprocess.run(
            cmd,
            check=True,
            capture_output=True,
            text=True,
        )
    except subprocess.CalledProcessError as exc:
        detail = (exc.stderr or exc.stdout or "").strip()
        raise AutoMergeError(
            f"command failed ({exc.returncode}): {' '.join(cmd)}: {detail}"
        ) from exc
    return completed.stdout


def parse_statuses(payload: dict) -> dict[str, ContextStatus]:
    """Extract the latest commit status per context from GitHub's combined status API."""
    latest: dict[str, ContextStatus] = {}
    for entry in payload.get("statuses", []):
        context = entry.get("context")
        state = entry.get("state")
        if not context or not state or context in latest:
            continue
        latest[context] = ContextStatus(
            state=str(state).lower(),
            description=str(entry.get("description") or ""),
            target_url=str(entry.get("target_url") or ""),
        )
    return latest


def fetch_pr_info(repo: str, pr: str, runner: CommandRunner) -> PullRequestInfo:
    raw = runner(
        ["pr", "view", str(pr), "--repo", repo, "--json", "state,headRefOid,url"]
    )
    data = json.loads(raw)
    return PullRequestInfo(
        state=str(data.get("state", "")).upper(),
        head_sha=str(data.get("headRefOid", "")),
        url=str(data.get("url", "")),
    )


def fetch_commit_statuses(
    repo: str, head_sha: str, runner: CommandRunner
) -> dict[str, ContextStatus]:
    raw = runner(["api", f"repos/{repo}/commits/{head_sha}/status"])
    return parse_statuses(json.loads(raw))


def format_status_summary(statuses: dict[str, ContextStatus]) -> str:
    parts = []
    for ctx in REQUIRED_CONTEXTS:
        info = statuses.get(ctx)
        if info is None:
            parts.append(f"{ctx}=missing")
        else:
            suffix = f" ({info.description})" if info.description else ""
            parts.append(f"{ctx}={info.state}{suffix}")
    return ", ".join(parts)


def wait_and_merge(
    *,
    repo: str,
    pr: str,
    head_sha: str,
    poll_interval: float = 30.0,
    timeout_seconds: float = 5400.0,
    permissions_grace_seconds: float = 180.0,
    max_query_errors: int = 5,
    runner: CommandRunner = run_gh,
    sleep: Callable[[float], None] = time.sleep,
    monotonic: Callable[[], float] = time.monotonic,
    log: Callable[[str], None] = print,
) -> str:
    """Poll Flathub statuses for `pr` and merge once both required checks succeed.

    Returns `"merged"` when this call performed the merge, or `"already_merged"`
    if the PR was already merged before this call completed.
    """
    start = monotonic()
    deadline = start + timeout_seconds
    build_succeeded_at: float | None = None
    consecutive_errors = 0

    while True:
        try:
            pr_info = fetch_pr_info(repo, pr, runner)
            if pr_info.state == "MERGED":
                log(f"PR #{pr} ({pr_info.url}) is already merged.")
                return "already_merged"
            if pr_info.state != "OPEN":
                raise AutoMergeError(
                    f"PR #{pr} ({pr_info.url}) is {pr_info.state}; refusing to merge."
                )
            if pr_info.head_sha != head_sha:
                raise AutoMergeError(
                    f"PR #{pr} head moved from {head_sha} to {pr_info.head_sha}; "
                    "refusing to merge unexpected commits."
                )

            statuses = fetch_commit_statuses(repo, head_sha, runner)
            consecutive_errors = 0
        except (AutoMergeError, json.JSONDecodeError) as exc:
            # Non-retryable state/drift errors must abort immediately.
            if isinstance(exc, AutoMergeError) and (
                "refusing to merge" in str(exc)
            ):
                raise
            consecutive_errors += 1
            if consecutive_errors > max_query_errors:
                raise AutoMergeError(
                    f"Aborting after {consecutive_errors} consecutive status query errors: {exc}"
                ) from exc
            remaining = deadline - monotonic()
            if remaining <= 0:
                raise AutoMergeError(
                    f"Timed out after transient query error: {exc}"
                ) from exc
            delay = min(poll_interval, remaining)
            log(
                f"Transient query error ({consecutive_errors}/{max_query_errors}): {exc}; "
                f"retrying in {delay:.0f}s."
            )
            sleep(delay)
            continue

        build = statuses.get(BUILD_CONTEXT)
        perms = statuses.get(PERMISSIONS_CONTEXT)
        summary = format_status_summary(statuses)

        for ctx, info in ((BUILD_CONTEXT, build), (PERMISSIONS_CONTEXT, perms)):
            if info is not None and info.state in FAILURE_STATES:
                url_note = f" ({info.target_url})" if info.target_url else ""
                desc_note = f": {info.description}" if info.description else ""
                raise AutoMergeError(
                    f"{ctx} reported {info.state}{desc_note}{url_note}; "
                    f"leaving PR #{pr} open for manual review."
                )

        if (
            build is not None
            and build.state == "success"
            and perms is not None
            and perms.state == "success"
        ):
            log(f"All required Flathub checks passed ({summary}); merging PR #{pr}.")
            runner(
                [
                    "pr",
                    "merge",
                    str(pr),
                    "--repo",
                    repo,
                    "--merge",
                    "--delete-branch",
                    "--match-head-commit",
                    head_sha,
                ]
            )
            log(f"Merged PR #{pr} ({pr_info.url}).")
            return "merged"

        now = monotonic()
        if build is not None and build.state == "success" and perms is None:
            if build_succeeded_at is None:
                build_succeeded_at = now
            grace_remaining = (build_succeeded_at + permissions_grace_seconds) - now
            if grace_remaining <= 0:
                raise AutoMergeError(
                    f"{BUILD_CONTEXT} succeeded, but {PERMISSIONS_CONTEXT} did not appear "
                    f"within {permissions_grace_seconds:.0f}s; refusing to merge PR #{pr} "
                    "without permissions verification."
                )
            remaining = deadline - now
            if remaining <= 0:
                raise AutoMergeError(
                    f"Timed out waiting for {PERMISSIONS_CONTEXT} ({summary}); "
                    f"PR #{pr} remains open ({pr_info.url})."
                )
            delay = min(PERMISSIONS_POLL_INTERVAL, poll_interval, grace_remaining, remaining)
            log(
                f"Waiting for {PERMISSIONS_CONTEXT} ({summary}); "
                f"rechecking in {delay:.0f}s."
            )
            sleep(delay)
            continue

        remaining = deadline - now
        if remaining <= 0:
            raise AutoMergeError(
                f"Timed out after {timeout_seconds:.0f}s waiting for Flathub checks "
                f"({summary}); PR #{pr} remains open ({pr_info.url})."
            )

        delay = min(poll_interval, remaining)
        log(f"Waiting for Flathub checks ({summary}); next poll in {delay:.0f}s.")
        sleep(delay)


def parse_args(argv: Sequence[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Wait for Flathub PR build + permissions checks and merge atomically."
    )
    parser.add_argument(
        "--repo",
        default="flathub/app.irori.Irori",
        help="Target Flathub GitHub repository (default: flathub/app.irori.Irori)",
    )
    parser.add_argument("--pr", required=True, help="Pull request number or URL")
    parser.add_argument(
        "--head-sha",
        required=True,
        help="Expected PR head commit SHA to guard against unexpected pushes",
    )
    parser.add_argument(
        "--poll-interval",
        type=float,
        default=30.0,
        help="Polling interval in seconds while waiting for build (default: 30)",
    )
    parser.add_argument(
        "--timeout-seconds",
        type=float,
        default=5400.0,
        help="Maximum total wait time in seconds before aborting (default: 5400)",
    )
    parser.add_argument(
        "--permissions-grace-seconds",
        type=float,
        default=180.0,
        help="Seconds to wait for flathub/permissions after flathub/build succeeds (default: 180)",
    )
    return parser.parse_args(argv)


def main(argv: Sequence[str] | None = None) -> int:
    args = parse_args(argv)
    try:
        wait_and_merge(
            repo=args.repo,
            pr=args.pr,
            head_sha=args.head_sha,
            poll_interval=args.poll_interval,
            timeout_seconds=args.timeout_seconds,
            permissions_grace_seconds=args.permissions_grace_seconds,
        )
    except AutoMergeError as exc:
        print(f"ERROR: {exc}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
