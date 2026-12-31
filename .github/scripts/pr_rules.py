#!/usr/bin/env python3
"""Check a pull request's branch, title, base, body, and Rust diff size.

The rules are documented in AGENTS.md ("Deterministic offline testing and PR metadata rules"):

- Branch: ``<type>/<short-kebab-description>``, for example ``fix/epic-login``.
- Title: a Conventional Commit header, ``<type>(<scope>): <summary>`` or
  ``<type>: <summary>``, with ``!`` before the colon for a breaking change.
- The branch's type and the title's type are the same.
- The base is ``main``, or another convention-named branch for stacked work.
- Body: must begin with ``## Plain-language summary`` (plain prose for end
  users, no fenced code blocks) followed by ``## Technical details``.
- Pull requests adding more than 1000 lines across ``*.rs`` files emit a
  non-blocking advisory warning and are tagged ``large-pr`` automatically.
- Added or modified ``*.rs`` files over 800 lines emit a non-blocking warning
  pointing to ``AGENTS.md``.
- UI changes require the review checklist and distinct before/after captures.
  The no-visual-change exception requires a reason, tests and current approval.
- Any key added, modified, or removed in ``crates/*/locales/en.json`` must keep
  all 19 ``<lang>.json`` catalogs in that crate synchronized with matching
  ``{placeholder}`` tokens.

Bot branches (Dependabot, Renovate) are exempt from the branch, body,
diff-size, and large-file rules.

Usage, with the values GitHub provides:

    PR_TITLE=... PR_HEAD=... PR_BASE=... PR_BODY=... python3 .github/scripts/pr_rules.py

or ``pr_rules.py --title ... --head ... --base ... --body-file ...`` locally.
Exits 1 and prints every problem when a rule is broken.
"""

from __future__ import annotations

import argparse
from collections.abc import Iterable, Mapping
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tomllib
import urllib.error
import urllib.parse
import urllib.request

# What each type is for; AGENTS.md has the same table.
TYPES = {
    "feat": "a new user-facing capability",
    "fix": "a bug fix",
    "perf": "a performance or memory improvement with no behaviour change",
    "refactor": "restructuring with no behaviour change",
    "docs": "documentation only (README, docs/, AGENTS.md, doc comments)",
    "test": "tests only",
    "i18n": "translations and locale catalogs only",
    "build": "Cargo manifests, dependencies, packaging/",
    "ci": ".github/ workflows and scripts",
    "chore": "maintenance that fits no other type",
    "revert": "reverting an earlier change",
}

MAIN = "main"
TITLE_MAX = 72
BOT_PREFIXES = ("dependabot/", "renovate/")
RS_ADDED_MAX = 1000
LARGE_PR_LABEL = "large-pr"
LARGE_PR_LABEL_COLOR = "fbca04"
LARGE_PR_LABEL_DESCRIPTION = "Pull request adds more than 1,000 lines across *.rs files"
LARGE_RS_WARN_LINES = 800
NO_VISUAL_CHANGE_LABEL = "no-visual-change"
DEPS_APPROVED_LABEL = "deps-approved"
COMPAT_CORPUS_PREFIX = "tests/compat_corpus/"
COMPAT_CORPUS_VERSION_RE = re.compile(r"^tests/compat_corpus/(v[0-9A-Za-z_.-]+)/")
LOCALE_CODES = (
    "en",
    "cs",
    "de",
    "es",
    "fr",
    "it",
    "nl",
    "pl",
    "pt",
    "pt_BR",
    "ro",
    "sv",
    "tr",
    "ru",
    "uk",
    "ja",
    "ko",
    "zh_Hans",
    "zh_Hant",
)
NON_LATIN_LOCALES = frozenset({"ru", "uk", "ja", "ko", "zh_Hans", "zh_Hant"})
PLACEHOLDER_RE = re.compile(r"\{([a-z_]+)\}")
_URL_RE = re.compile(r"https?://\S+")
_ENV_ASSIGN_RE = re.compile(r"\b[A-Z][A-Z0-9_]+=\S+")
_CODE_LITERAL_RE = re.compile(r"(?:\^.*\$|~/|\\\.|<[a-z-]+>|\b\w+\.(?:ini|json|zip|exe|dll|sh|cfg|toml|yaml)\b)")
_ASCII_WORD_RE = re.compile(r"[A-Za-z]{2,}")
_I18N_INVARIANT_WORDS = frozenset(
    {
        "irori",
        "steam",
        "deck",
        "workshop",
        "gog",
        "galaxy",
        "epic",
        "games",
        "amazon",
        "prime",
        "gaming",
        "itch",
        "xbox",
        "playstation",
        "game",
        "pass",
        "lutris",
        "heroic",
        "bottles",
        "playnite",
        "launchbox",
        "emudeck",
        "retrodeck",
        "retroarch",
        "retroachievements",
        "romm",
        "jolt",
        "nexus",
        "mods",
        "proton",
        "protondb",
        "wine",
        "gptk",
        "umu",
        "dxvk",
        "vkd3d",
        "vulkan",
        "opengl",
        "directx",
        "direct3d",
        "metal",
        "gamescope",
        "mangohud",
        "optiscaler",
        "optifg",
        "optipatcher",
        "reshade",
        "renodx",
        "rtss",
        "rivatuner",
        "statistics",
        "server",
        "ludusavi",
        "sunshine",
        "aurelia",
        "flatpak",
        "appimage",
        "wayland",
        "xwayland",
        "dlss",
        "fsr",
        "xess",
        "hdr",
        "vrr",
        "fps",
        "gpu",
        "cpu",
        "ram",
        "vram",
        "bios",
        "rom",
        "roms",
        "iso",
        "sha",
        "big",
        "picture",
        "vkbasalt",
        "winetricks",
        "crossover",
        "gamemode",
        "ntsync",
        "esync",
        "fsync",
        "msync",
        "sdl",
        "xinput",
        "directinput",
        "api",
        "url",
        "http",
        "https",
        "osk",
        "nvidia",
        "amd",
        "intel",
        "apple",
        "linux",
        "windows",
        "macos",
        "steamos",
        "lcd",
        "oled",
        "anr",
        "fg",
        "mlfg",
        "rdna",
        "anti",
        "lag",
        "reflex",
        "smooth",
        "motion",
        "apex",
        "neural",
        "rendering",
        "discord",
        "rich",
        "presence",
        "runtime",
        "performance",
        "hud",
        "pcgamingwiki",
        "areweanticheatyet",
        "igdb",
        "steamgriddb",
        "howlongtobeat",
        "fakenvapi",
        "nvapi",
        "lsfg",
        "afmf",
        "rsr",
        "nis",
        "smaa",
        "fxaa",
        "cas",
        "dls",
        "wi",
        "fi",
        "ctrl",
        "shift",
        "alt",
        "tab",
        "esc",
        "enter",
        "min",
        "sec",
        "ms",
        "hz",
        "gib",
        "mib",
        "gb",
        "mb",
        "kb",
        "tb",
        "via",
        "frame",
        "gen",
        "low",
    }
)
GITHUB_REPO_RE = re.compile(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$")
HTTP_TIMEOUT_SECS = 30

BODY_SUMMARY_HEADING = "Plain-language summary"
BODY_TECHNICAL_HEADING = "Technical details"
BODY_SUMMARY_MIN_CHARS = 30
BODY_SUMMARY_MIN_WORDS = 5
BODY_TECHNICAL_MIN_CHARS = 20

_TYPE = "|".join(TYPES)
BRANCH_RE = re.compile(rf"^(?P<type>{_TYPE})/(?P<name>[a-z0-9]+(?:[-.][a-z0-9]+)*)$")
TITLE_RE = re.compile(
    rf"^(?P<type>{_TYPE})(?:\((?P<scope>[a-z0-9]+(?:[-/][a-z0-9]+)*)\))?(?P<breaking>!)?: (?P<summary>.+)$"
)
HTML_COMMENT_RE = re.compile(r"<!--.*?-->", re.DOTALL)
FENCE_OPEN_RE = re.compile(r"^ {0,3}(`{3,}|~{3,})([^\n]*)$")
H2_HEADING_RE = re.compile(r"^ {0,3}##[ \t]+(.+?)(?:[ \t]+#+[ \t]*)?$")
UI_FEATURE_SRC_RE = re.compile(r"^crates/feature-[^/]+/src/")
GITHUB_ATTACHMENT_RE = re.compile(r"https://github\.com/user-attachments/assets/[a-zA-Z0-9-]+")


def branch_type(branch: str) -> str | None:
    match = BRANCH_RE.match(branch)
    return match["type"] if match else None


def load_excluded_crates(repo_root: Path | None = None) -> tuple[str, ...]:
    """Return ``[workspace].exclude`` prefixes from root ``Cargo.toml`` (vendored crates)."""
    root = (repo_root or Path.cwd()).resolve()
    cargo = root / "Cargo.toml"
    if not cargo.is_file():
        return ()
    try:
        manifest = tomllib.loads(cargo.read_text(encoding="utf-8"))
    except (OSError, tomllib.TOMLDecodeError):
        return ()
    raw = manifest.get("workspace", {}).get("exclude", [])
    return tuple(str(p).replace("\\", "/").rstrip("/") + "/" for p in raw if str(p).strip())


def rs_added_from_numstat(output: str, excluded_prefixes: Iterable[str] = ()) -> int:
    """Sum added lines across ``git diff --numstat`` entries, skipping vendored exclusions."""
    prefixes = tuple(p.replace("\\", "/").rstrip("/") + "/" for p in excluded_prefixes if p)
    total = 0
    for line in output.splitlines():
        if not line.strip():
            continue
        parts = line.split("\t", 2)
        if len(parts) < 3:
            added, path = parts[0], ""
        else:
            added, _, path = parts
        norm_path = path.replace("\\", "/").lstrip("./")
        if prefixes and any(norm_path.startswith(pref) for pref in prefixes):
            continue
        if added.isdigit():
            total += int(added)
    return total


def rs_added_from_pr_files(
    files: Iterable[Mapping[str, object]],
    excluded_prefixes: Iterable[str] = (),
) -> int:
    """Sum added lines across GitHub PR file entries for active ``*.rs`` files."""
    prefixes = tuple(p.replace("\\", "/").rstrip("/") + "/" for p in excluded_prefixes if p)
    total = 0
    for entry in files:
        raw_name = entry.get("filename")
        if not isinstance(raw_name, str):
            continue
        norm_path = raw_name.replace("\\", "/").lstrip("./")
        if not norm_path.endswith(".rs"):
            continue
        if prefixes and any(norm_path.startswith(pref) for pref in prefixes):
            continue
        additions = entry.get("additions")
        if isinstance(additions, int) and not isinstance(additions, bool) and additions > 0:
            total += additions
    return total


def check_large_pr(
    rs_added: int | None,
    *,
    bot: bool = False,
    limit: int = RS_ADDED_MAX,
) -> list[str]:
    """Return a non-blocking advisory warning when a non-bot PR exceeds ``limit`` added ``*.rs`` lines."""
    if bot or rs_added is None or rs_added <= limit:
        return []
    return [
        f"This pull request adds {rs_added} lines across *.rs files (advisory threshold is {limit}). "
        f"The '{LARGE_PR_LABEL}' label is applied automatically; consider splitting unrelated changes "
        "when practical."
    ]


def _github_api_request(
    url: str,
    *,
    token: str,
    method: str = "GET",
    payload: Mapping[str, object] | None = None,
) -> tuple[int, object, str | None]:
    headers = {
        "Accept": "application/vnd.github+json",
        "Authorization": f"Bearer {token}",
        "User-Agent": "irori-pr-rules",
        "X-GitHub-Api-Version": "2022-11-28",
    }
    data: bytes | None = None
    if payload is not None:
        data = json.dumps(payload).encode("utf-8")
        headers["Content-Type"] = "application/json"
    req = urllib.request.Request(url, data=data, headers=headers, method=method)
    try:
        with urllib.request.urlopen(req, timeout=HTTP_TIMEOUT_SECS) as resp:
            raw = resp.read().decode("utf-8")
            body = json.loads(raw) if raw.strip() else None
            return resp.status, body, resp.headers.get("Link")
    except urllib.error.HTTPError as exc:
        raw = exc.read().decode("utf-8", errors="replace")
        try:
            body = json.loads(raw) if raw.strip() else None
        except json.JSONDecodeError:
            body = raw
        return exc.code, body, None


def _next_link(link_header: str | None) -> str | None:
    if not link_header:
        return None
    for part in link_header.split(","):
        if 'rel="next"' in part:
            match = re.search(r"<([^>]+)>", part)
            if match:
                return match.group(1)
    return None


def _github_api_get_all(url: str, *, token: str, max_pages: int = 30) -> list[dict[str, object]]:
    items: list[dict[str, object]] = []
    next_url: str | None = url
    for _ in range(max_pages):
        if not next_url:
            break
        status, body, link_header = _github_api_request(next_url, token=token)
        if status >= 400 or not isinstance(body, list):
            raise RuntimeError(f"GitHub API GET {next_url} failed with HTTP {status}")
        items.extend(entry for entry in body if isinstance(entry, dict))
        next_url = _next_link(link_header)
    return items


def resolve_open_pr_for_sha(
    *,
    repo: str,
    head_sha: str,
    token: str,
    head_owner: str | None = None,
    head_branch: str | None = None,
    api_url: str = "https://api.github.com",
) -> tuple[int, str] | None:
    """Resolve ``(pr_number, head_ref)`` for an open PR currently at ``head_sha``.

    Supports both internal and fork pull requests triggered via ``workflow_run``
    (where ``github.event.workflow_run.pull_requests`` is empty for forks).
    Returns ``None`` when the PR was already closed or superseded by a newer push.
    """
    if not GITHUB_REPO_RE.match(repo):
        raise ValueError(f"Invalid GitHub repository '{repo}'")
    sha = head_sha.strip()
    if not sha:
        raise ValueError("Missing head_sha for pull request resolution")

    base_api = api_url.rstrip("/")
    urls: list[str] = []
    if head_owner and head_owner.strip() and head_branch and head_branch.strip():
        head_filter = urllib.parse.quote(f"{head_owner.strip()}:{head_branch.strip()}", safe=":")
        urls.append(f"{base_api}/repos/{repo}/pulls?state=open&head={head_filter}&per_page=100")
    urls.append(f"{base_api}/repos/{repo}/pulls?state=open&per_page=100")

    for url in urls:
        pulls = _github_api_get_all(url, token=token)
        for pr in pulls:
            number = pr.get("number")
            head_obj = pr.get("head")
            if (
                isinstance(number, int)
                and not isinstance(number, bool)
                and number > 0
                and isinstance(head_obj, dict)
                and head_obj.get("sha") == sha
                and isinstance(head_obj.get("ref"), str)
            ):
                return number, head_obj["ref"]
    return None


def sync_large_pr_label(
    *,
    repo: str,
    pr_number: int,
    head: str,
    token: str,
    repo_root: Path | None = None,
    api_url: str = "https://api.github.com",
    limit: int = RS_ADDED_MAX,
) -> tuple[str, int]:
    """Ensure ``LARGE_PR_LABEL`` is set iff a non-bot PR adds more than ``limit`` ``*.rs`` lines."""
    if not GITHUB_REPO_RE.match(repo):
        raise ValueError(f"Invalid GitHub repository '{repo}'")
    if pr_number <= 0:
        raise ValueError(f"Invalid pull request number '{pr_number}'")
    if head.startswith(BOT_PREFIXES):
        return "skipped-bot", 0

    base_api = api_url.rstrip("/")
    files = _github_api_get_all(
        f"{base_api}/repos/{repo}/pulls/{pr_number}/files?per_page=100",
        token=token,
    )
    rs_added = rs_added_from_pr_files(files, excluded_prefixes=load_excluded_crates(repo_root))
    labels = _github_api_get_all(
        f"{base_api}/repos/{repo}/issues/{pr_number}/labels?per_page=100",
        token=token,
    )
    has_label = any(
        isinstance(entry.get("name"), str) and entry["name"].strip() == LARGE_PR_LABEL
        for entry in labels
    )

    if rs_added > limit:
        if has_label:
            return "kept", rs_added
        create_status, _, _ = _github_api_request(
            f"{base_api}/repos/{repo}/labels",
            token=token,
            method="POST",
            payload={
                "name": LARGE_PR_LABEL,
                "color": LARGE_PR_LABEL_COLOR,
                "description": LARGE_PR_LABEL_DESCRIPTION,
            },
        )
        if create_status >= 400 and create_status != 422:
            raise RuntimeError(f"Failed to ensure label '{LARGE_PR_LABEL}' (HTTP {create_status})")
        add_status, _, _ = _github_api_request(
            f"{base_api}/repos/{repo}/issues/{pr_number}/labels",
            token=token,
            method="POST",
            payload={"labels": [LARGE_PR_LABEL]},
        )
        if add_status >= 400:
            raise RuntimeError(f"Failed to add label '{LARGE_PR_LABEL}' (HTTP {add_status})")
        return "added", rs_added

    if has_label:
        encoded = urllib.parse.quote(LARGE_PR_LABEL, safe="")
        del_status, _, _ = _github_api_request(
            f"{base_api}/repos/{repo}/issues/{pr_number}/labels/{encoded}",
            token=token,
            method="DELETE",
        )
        if del_status >= 400 and del_status != 404:
            raise RuntimeError(f"Failed to remove label '{LARGE_PR_LABEL}' (HTTP {del_status})")
        return "removed", rs_added

    return "unchanged", rs_added


def git_rs_added(base_sha: str, head_sha: str, repo_root: Path | None = None) -> int:
    """Count added lines across active ``*.rs`` files between two commits."""
    root = (repo_root or Path.cwd()).resolve()
    proc = subprocess.run(
        ["git", "diff", "--numstat", f"{base_sha}...{head_sha}", "--", "*.rs"],
        cwd=root,
        check=True,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    return rs_added_from_numstat(proc.stdout, excluded_prefixes=load_excluded_crates(root))


def check_large_rs_files(
    file_line_counts: Mapping[str, int],
    limit: int = LARGE_RS_WARN_LINES,
) -> list[str]:
    """Return non-blocking advisory warnings for touched ``*.rs`` files over ``limit`` lines."""
    warnings: list[str] = []
    for path, count in sorted(file_line_counts.items()):
        if count > limit:
            warnings.append(
                f"'{path}' has {count} lines (recommended module ceiling is {limit}). "
                "Consider splitting it into a thin facade plus submodules per AGENTS.md."
            )
    return warnings


def git_large_rs_warnings(
    base_sha: str,
    head_sha: str,
    repo_root: Path | None = None,
    limit: int = LARGE_RS_WARN_LINES,
) -> list[str]:
    """Inspect added or modified ``*.rs`` files in git diff and warn when over ``limit`` lines."""
    root = (repo_root or Path.cwd()).resolve()
    proc = subprocess.run(
        [
            "git",
            "diff",
            "--name-only",
            "--diff-filter=AM",
            f"{base_sha}...{head_sha}",
            "--",
            "*.rs",
        ],
        cwd=root,
        check=True,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    excluded = load_excluded_crates(root)
    counts: dict[str, int] = {}
    for rel in proc.stdout.splitlines():
        rel = rel.strip()
        if not rel:
            continue
        norm = rel.replace("\\", "/").lstrip("./")
        if any(norm.startswith(pref) for pref in excluded):
            continue
        file_path = root / rel
        if file_path.is_file():
            try:
                counts[rel] = len(file_path.read_text(encoding="utf-8").splitlines())
            except OSError:
                continue
    return check_large_rs_files(counts, limit=limit)


def is_ui_path(path: str) -> bool:
    """Return True when ``path`` is a UI source file in the app or website."""
    normalized = path.replace("\\", "/").lstrip("./")
    return (
        normalized.startswith(("crates/ui/src/", "crates/ui-kit/src/", "crates/ui-desktop/src/",
                               "crates/ui-dialogs/src/", "crates/ui-bigpicture/src/",
                               "crates/prefix-ui/src/", "assets/themes/", "assets/brand/"))
        or bool(UI_FEATURE_SRC_RE.match(normalized))
        or normalized.startswith("crates/irori/src/shell")
        or normalized.startswith("website/src/")
    )


def _strip_fenced_blocks(text: str) -> str:
    """Return ``text`` with fenced code blocks removed."""
    kept: list[str] = []
    in_fence = False
    fence_char = ""
    fence_len = 0
    for line in text.splitlines():
        if not in_fence:
            fence_match = FENCE_OPEN_RE.match(line)
            if fence_match and not (
                fence_match.group(1)[0] == "`" and "`" in fence_match.group(2)
            ):
                in_fence = True
                fence_char = fence_match.group(1)[0]
                fence_len = len(fence_match.group(1))
                continue
            kept.append(line)
        else:
            stripped = line.lstrip(" ")
            leading_spaces = len(line) - len(stripped)
            if (
                leading_spaces <= 3
                and stripped.startswith(fence_char * fence_len)
                and stripped.rstrip(" \t") == fence_char * len(stripped.rstrip(" \t"))
            ):
                in_fence = False
    return "\n".join(kept)


UI_CHECKS = (
    "Existing actions and saved choices preserved",
    "Copy, states and recovery reviewed",
    "Keyboard, focus and applicable controller paths checked",
    "Themes, scaling and affected viewports checked",
)


def _capture_urls(lines: list[str]) -> set[str]:
    """Inspect the description only. Never request contributor-provided URLs."""
    urls = set()
    for line in lines:
        if line.startswith(("    ", "\t", ">")):
            continue
        visible = re.sub(r"`[^`]*`", "", line)
        urls.update(GITHUB_ATTACHMENT_RE.findall(visible))
        urls.update(re.findall(r"!\[[^\]]*\]\((https://[^\s)]+)\)", visible))
        urls.update(re.findall(r"""<img\b[^>]*?\ssrc=["'](https://[^"'\s]+)["']""", visible, re.I))
    return {url.split("#")[0].split("?")[0] for url in urls}


def _ui_sections(body: str) -> dict[str, list[str]]:
    sections: dict[str, list[str]] = {}
    active = False
    part = ""
    for line in _strip_fenced_blocks(HTML_COMMENT_RE.sub("", body)).splitlines():
        heading = H2_HEADING_RE.match(line)
        if heading:
            active = heading[1].strip().lower() == "ui review"
            part = "checklist"
        elif active:
            if line.startswith("### "):
                part = line[4:].strip().lower()
            else:
                sections.setdefault(part, []).append(line)
    return sections


def _has_detail(lines: list[str], label: str) -> bool:
    for line in lines:
        if line.startswith(label):
            value = line[len(label):].strip(" `*_").casefold()
            if value not in {"", "none", "n/a", "todo", "tbd", "pending", "not run"} and any(
                c.isalnum() for c in value
            ):
                return True
    return False


def current_approval(reviews: Iterable[dict], owners: str, author: str, head: str) -> bool:
    """Only individual default owners from the base revision can grant a waiver."""
    if not author or not head:
        return False
    maintainers = set()
    for line in owners.splitlines():
        fields = line.partition("#")[0].split()
        if fields and fields[0] == "*":
            maintainers = {name[1:].lower() for name in fields[1:] if name.startswith("@")}
    maintainers.discard(author.lower())
    # Reviews arrive chronologically. Comments do not cancel an approval.
    approved = set()
    for review in reviews:
        login = ((review.get("user") or {}).get("login") or "").lower()
        if login not in maintainers or review.get("commit_id") != head:
            continue
        state = review.get("state")
        if state == "APPROVED":
            approved.add(login)
        elif state in {"DISMISSED", "CHANGES_REQUESTED"}:
            approved.discard(login)
    return bool(approved)


def _waiver_approved(base: str, head: str) -> bool:
    reviews_path = os.environ.get("PR_REVIEWS_FILE")
    if not reviews_path:
        return False
    pages = json.loads(Path(reviews_path).read_text(encoding="utf-8"))
    owners = subprocess.check_output(["git", "show", f"{base}:.github/CODEOWNERS"], text=True)
    return current_approval(
        (review for page in pages for review in page),
        owners, os.environ.get("PR_AUTHOR", ""), head,
    )


def check_ui_screenshots(
    changed_files: Iterable[str],
    body: str | None,
    *,
    labels: Iterable[str] = (),
    approved: bool = False,
) -> list[str]:
    """Require before/after evidence or an explicitly reviewed exception."""
    sections = _ui_sections(body or "")
    if not any(map(is_ui_path, changed_files)) and not any(
        line.startswith("- [x] ") for line in sections.get("checklist", [])
    ):
        return []
    checklist = sections.get("checklist", [])
    checked = {line[6:].strip() for line in checklist if line.startswith(("- [x] ", "- [X] "))}
    missing = [item for item in UI_CHECKS if item not in checked]
    errors = []
    if missing:
        errors.append("Complete ## UI review in the PR template: " + ", ".join(missing))
    if not _has_detail(checklist, "Tests run:"):
        errors.append("Describe the relevant tests and results under 'Tests run:'.")
    if NO_VISUAL_CHANGE_LABEL in labels:
        if not _has_detail(checklist, "Why unchanged:"):
            errors.append("Explain the no-visual-change exception under 'Why unchanged:'.")
        if not approved:
            errors.append("The exception requires another maintainer's approval on the current commit.")
    else:
        before = _capture_urls(sections.get("before", []))
        after = _capture_urls(sections.get("after", []))
        if not before or not after or before & after:
            errors.append("Attach distinct screenshots or recordings under ### Before and ### After "
                          "in ## UI review. See CONTRIBUTING.md for the no-visual-change exception.")
    return errors


def _placeholders(text: str) -> set[str]:
    return set(PLACEHOLDER_RE.findall(text))


def _is_untranslated_english_prose(text: str, key: str = "") -> bool:
    """Return True when ``text`` contains >= 3 non-brand English words (unlikely invariant in non-Latin locales)."""
    if _CODE_LITERAL_RE.search(text):
        return False
    if key.endswith("placeholder") and "," in text:
        return False
    cleaned = _URL_RE.sub("", _ENV_ASSIGN_RE.sub("", PLACEHOLDER_RE.sub("", text)))
    if cleaned.count(" ") < 2:
        return False
    non_brand = [w for w in _ASCII_WORD_RE.findall(cleaned) if w.lower() not in _I18N_INVARIANT_WORDS]
    return len(non_brand) >= 3


def _parse_locale_json(raw: bytes | str) -> tuple[dict[str, object] | None, str | None]:
    """Parse a flat UTF-8 locale catalog, rejecting invalid UTF-8, non-objects, and duplicate keys."""
    if isinstance(raw, bytes):
        try:
            text = raw.decode("utf-8")
        except UnicodeDecodeError as exc:
            return None, f"invalid UTF-8 ({exc})"
    else:
        text = raw

    duplicates: list[str] = []

    def _no_dup_pairs(pairs: list[tuple[str, object]]) -> dict[str, object]:
        seen: set[str] = set()
        out: dict[str, object] = {}
        for key, val in pairs:
            if key in seen and key not in duplicates:
                duplicates.append(key)
            seen.add(key)
            out[key] = val
        return out

    try:
        parsed = json.loads(text, object_pairs_hook=_no_dup_pairs)
    except json.JSONDecodeError as exc:
        return None, f"invalid JSON ({exc.msg} at line {exc.lineno})"
    if not isinstance(parsed, dict):
        return None, "root value must be a flat JSON object"
    if duplicates:
        sample = ", ".join(duplicates[:5])
        if len(duplicates) > 5:
            sample += f" (+{len(duplicates) - 5} more)"
        return None, f"duplicate JSON key(s): {sample}"
    return parsed, None


def check_i18n_catalog_parity(
    crate_locales_dir: str,
    base_en: Mapping[str, object],
    head_catalogs: Mapping[str, Mapping[str, object] | None],
    *,
    locales: Iterable[str] = LOCALE_CODES,
    parse_errors: Mapping[str, str] | None = None,
) -> list[str]:
    """Verify touched or removed keys in ``en.json`` stay synchronized across all 19 locales."""
    problems: list[str] = []
    locale_list = tuple(locales)
    err_map = parse_errors or {}
    head_en = head_catalogs.get("en")
    if head_en is None:
        detail = f" ({err_map['en']})" if "en" in err_map else ""
        return [f"{crate_locales_dir}/en.json: missing or invalid JSON catalog{detail}."]

    touched_keys = sorted(k for k, v in head_en.items() if base_en.get(k) != v)
    removed_keys = sorted(k for k in base_en if k not in head_en)
    if not touched_keys and not removed_keys:
        return []

    for code in locale_list:
        cat = head_catalogs.get(code)
        if cat is None:
            detail = f" ({err_map[code]})" if code in err_map else ""
            problems.append(
                f"{crate_locales_dir}/{code}.json: missing or invalid JSON catalog{detail} while "
                f"{crate_locales_dir}/en.json changed."
            )
            continue

        missing = [
            k
            for k in touched_keys
            if not isinstance(cat.get(k), str) or not str(cat.get(k)).strip()
        ]
        if missing:
            sample = ", ".join(missing[:5])
            if len(missing) > 5:
                sample += f" (+{len(missing) - 5} more)"
            problems.append(
                f"{crate_locales_dir}/{code}.json is missing non-empty translations for touched "
                f"English key(s): {sample}. Update all 19 locale files per AGENTS.md."
            )

        if code == "en":
            continue

        orphans = [k for k in removed_keys if k in cat]
        if orphans:
            sample = ", ".join(orphans[:5])
            if len(orphans) > 5:
                sample += f" (+{len(orphans) - 5} more)"
            problems.append(
                f"{crate_locales_dir}/{code}.json still contains key(s) removed from en.json: {sample}."
            )

        bad_placeholders = [
            k
            for k in touched_keys
            if isinstance(cat.get(k), str)
            and isinstance(head_en.get(k), str)
            and _placeholders(str(cat[k])) != _placeholders(str(head_en[k]))
        ]
        if bad_placeholders:
            sample = ", ".join(bad_placeholders[:5])
            if len(bad_placeholders) > 5:
                sample += f" (+{len(bad_placeholders) - 5} more)"
            problems.append(
                f"{crate_locales_dir}/{code}.json has mismatched '{{placeholder}}' tokens vs en.json "
                f"for key(s): {sample}."
            )

        if code in NON_LATIN_LOCALES:
            copied_english = [
                k
                for k in touched_keys
                if isinstance(cat.get(k), str)
                and isinstance(head_en.get(k), str)
                and cat[k] == head_en[k]
                and _is_untranslated_english_prose(str(head_en[k]), k)
            ]
            if copied_english:
                sample = ", ".join(copied_english[:5])
                if len(copied_english) > 5:
                    sample += f" (+{len(copied_english) - 5} more)"
                problems.append(
                    f"{crate_locales_dir}/{code}.json copies English prose verbatim for touched "
                    f"key(s): {sample}. Translate them into {code} instead of leaving English stubs."
                )

    return problems


def _check_single_locale_against_en(
    crate_locales_dir: str,
    code: str,
    head_en: Mapping[str, object],
    head_cat: Mapping[str, object] | None,
    base_cat: Mapping[str, object] | None,
    *,
    parse_error: str | None = None,
    already_checked_touched: set[str] | None = None,
    already_checked_removed: set[str] | None = None,
) -> list[str]:
    """Validate a modified locale catalog even when ``en.json`` itself was not modified."""
    if head_cat is None:
        detail = f" ({parse_error})" if parse_error else ""
        return [f"{crate_locales_dir}/{code}.json: missing or invalid JSON catalog{detail}."]

    problems: list[str] = []
    skip_touched = already_checked_touched or set()
    skip_removed = already_checked_removed or set()

    blank_keys = sorted(
        k
        for k, v in head_cat.items()
        if k not in skip_touched and (not isinstance(v, str) or not v.strip())
    )
    if blank_keys:
        sample = ", ".join(blank_keys[:5])
        if len(blank_keys) > 5:
            sample += f" (+{len(blank_keys) - 5} more)"
        problems.append(
            f"{crate_locales_dir}/{code}.json has empty or non-string translation value(s) for: {sample}."
        )

    if code == "en":
        return problems

    orphans = sorted(k for k in head_cat if k not in head_en and k not in skip_removed)
    if orphans:
        sample = ", ".join(orphans[:5])
        if len(orphans) > 5:
            sample += f" (+{len(orphans) - 5} more)"
        problems.append(
            f"{crate_locales_dir}/{code}.json contains orphan key(s) absent from en.json: {sample}."
        )

    bad_placeholders = sorted(
        k
        for k, v in head_cat.items()
        if k not in skip_touched
        and k in head_en
        and isinstance(v, str)
        and isinstance(head_en.get(k), str)
        and _placeholders(v) != _placeholders(str(head_en[k]))
    )
    if bad_placeholders:
        sample = ", ".join(bad_placeholders[:5])
        if len(bad_placeholders) > 5:
            sample += f" (+{len(bad_placeholders) - 5} more)"
        problems.append(
            f"{crate_locales_dir}/{code}.json has mismatched '{{placeholder}}' tokens vs en.json "
            f"for key(s): {sample}."
        )

    if base_cat is not None:
        dropped = sorted(k for k in base_cat if k in head_en and k not in head_cat)
        if dropped:
            sample = ", ".join(dropped[:5])
            if len(dropped) > 5:
                sample += f" (+{len(dropped) - 5} more)"
            problems.append(
                f"{crate_locales_dir}/{code}.json dropped existing translation(s) still in en.json: {sample}."
            )

    return problems


def _git_read_json_dict(
    root: Path, rev: str, rel_path: str
) -> tuple[bool, dict[str, object] | None, str | None]:
    """Return ``(exists, parsed_dict_or_none, parse_error_or_none)`` for ``rev:rel_path``."""
    proc = subprocess.run(
        ["git", "show", f"{rev}:{rel_path}"],
        cwd=root,
        check=False,
        capture_output=True,
    )
    if proc.returncode != 0:
        return False, None, None
    parsed, err = _parse_locale_json(proc.stdout)
    return True, parsed, err


def _disk_read_json_dict(
    root: Path, rel_path: str
) -> tuple[bool, dict[str, object] | None, str | None]:
    """Return ``(exists, parsed_dict_or_none, parse_error_or_none)`` for working-tree ``rel_path``."""
    file_path = root / rel_path
    if not file_path.is_file():
        return False, None, None
    try:
        raw = file_path.read_bytes()
    except OSError as exc:
        return True, None, str(exc)
    parsed, err = _parse_locale_json(raw)
    return True, parsed, err


def _parse_locale_diff_entries(
    name_status_output: str,
    excluded_prefixes: Iterable[str] = (),
) -> tuple[
    dict[str, set[str]],
    dict[tuple[str, str], str],
    list[str],
]:
    """Parse ``git diff --name-status -M`` output for ``crates/*/locales/*.json``."""
    touched_by_dir: dict[str, set[str]] = {}
    old_path_by_head: dict[tuple[str, str], str] = {}
    unknown_locale_problems: list[str] = []
    valid_codes = frozenset(LOCALE_CODES)
    excluded = tuple(excluded_prefixes)

    for raw_line in name_status_output.splitlines():
        if not raw_line.strip():
            continue
        parts = raw_line.split("\t")
        status = parts[0].strip()
        if status.startswith(("R", "C")) and len(parts) >= 3:
            old_rel = parts[1].strip().replace("\\", "/")
            new_rel = parts[2].strip().replace("\\", "/")
        elif len(parts) >= 2:
            old_rel = None
            new_rel = parts[1].strip().replace("\\", "/")
        else:
            continue

        if excluded and any(new_rel.startswith(pref) for pref in excluded):
            continue

        p = Path(new_rel)
        if len(p.parts) != 4 or p.parts[0] != "crates" or p.parts[2] != "locales" or p.suffix != ".json":
            continue
        locales_dir = p.parent.as_posix()
        code = p.stem
        if code not in valid_codes:
            if not status.startswith("D"):
                unknown_locale_problems.append(
                    f"{new_rel}: unknown locale code '{code}' (expected one of {', '.join(LOCALE_CODES)})."
                )
            continue
        touched_by_dir.setdefault(locales_dir, set()).add(code)
        if old_rel is not None:
            old_path_by_head[(locales_dir, code)] = old_rel

    return touched_by_dir, old_path_by_head, unknown_locale_problems


def _evaluate_touched_locales(
    touched_by_dir: Mapping[str, set[str]],
    old_path_by_head: Mapping[tuple[str, str], str],
    read_base,
    read_head,
) -> list[str]:
    problems: list[str] = []
    for locales_dir in sorted(touched_by_dir):
        touched_codes = touched_by_dir[locales_dir]
        en_rel = f"{locales_dir}/en.json"
        en_exists_head, head_en, en_err = read_head(en_rel)
        if not en_exists_head:
            any_other = any(
                read_head(f"{locales_dir}/{code}.json")[0]
                for code in LOCALE_CODES
                if code != "en"
            )
            if not any_other:
                continue

        old_en_rel = old_path_by_head.get((locales_dir, "en"))
        if old_en_rel is None:
            for (d, c), old_p in old_path_by_head.items():
                if d == locales_dir and Path(old_p).stem == c:
                    old_en_rel = f"{Path(old_p).parent.as_posix()}/en.json"
                    break
        if old_en_rel is None:
            old_en_rel = en_rel

        base_exists, base_en, _ = read_base(old_en_rel)
        if not base_exists or base_en is None:
            base_en = {}

        checked_touched: set[str] = set()
        checked_removed: set[str] = set()
        ran_full_en_parity = False

        if "en" in touched_codes or head_en is None:
            head_catalogs: dict[str, Mapping[str, object] | None] = {"en": head_en}
            parse_errors: dict[str, str] = {}
            if en_err:
                parse_errors["en"] = en_err
            for code in LOCALE_CODES:
                if code == "en":
                    continue
                _, parsed, err = read_head(f"{locales_dir}/{code}.json")
                head_catalogs[code] = parsed
                if err:
                    parse_errors[code] = err
            if head_en is not None:
                checked_touched = {k for k, v in head_en.items() if base_en.get(k) != v}
                checked_removed = {k for k in base_en if k not in head_en}
            parity_errs = check_i18n_catalog_parity(
                locales_dir,
                base_en,
                head_catalogs,
                parse_errors=parse_errors,
            )
            problems.extend(parity_errs)
            ran_full_en_parity = bool(checked_touched or checked_removed or head_en is None)

        if head_en is None:
            continue

        for code in sorted(touched_codes):
            _, head_cat, head_err = read_head(f"{locales_dir}/{code}.json")
            if head_cat is None and ran_full_en_parity:
                continue
            old_code_rel = old_path_by_head.get((locales_dir, code))
            if old_code_rel is None:
                old_code_rel = f"{Path(old_en_rel).parent.as_posix()}/{code}.json"
            _, base_cat, _ = read_base(old_code_rel)
            problems.extend(
                _check_single_locale_against_en(
                    locales_dir,
                    code,
                    head_en,
                    head_cat,
                    base_cat,
                    parse_error=head_err,
                    already_checked_touched=checked_touched,
                    already_checked_removed=checked_removed,
                )
            )

    return problems


def discover_locale_dirs(repo_root: Path) -> list[str]:
    """Auto-discover active ``crates/*/locales`` directories containing JSON catalogs."""
    root = repo_root.resolve()
    excluded = load_excluded_crates(root)
    crates_dir = root / "crates"
    if not crates_dir.is_dir():
        return []
    found: list[str] = []
    for child in sorted(crates_dir.iterdir()):
        if not child.is_dir():
            continue
        crate_prefix = f"crates/{child.name}/"
        if any(crate_prefix.startswith(pref) for pref in excluded):
            continue
        loc_dir = child / "locales"
        if not loc_dir.is_dir():
            continue
        if (loc_dir / "en.json").is_file() or any(loc_dir.glob("*.json")):
            found.append(f"crates/{child.name}/locales")
    return found


def check_all_i18n_catalogs(repo_root: Path | None = None) -> list[str]:
    """Validate 19-locale parity, placeholders, and cross-crate uniqueness across all ``crates/*/locales/``."""
    root = (repo_root or Path.cwd()).resolve()
    valid_codes = frozenset(LOCALE_CODES)
    problems: list[str] = []
    seen_keys: dict[str, str] = {}

    for locales_dir in discover_locale_dirs(root):
        dir_path = root / locales_dir
        for json_file in sorted(dir_path.glob("*.json")):
            if json_file.stem not in valid_codes:
                problems.append(
                    f"{locales_dir}/{json_file.name}: unknown locale code '{json_file.stem}' "
                    f"(expected one of {', '.join(LOCALE_CODES)})."
                )

        en_rel = f"{locales_dir}/en.json"
        _, en_cat, en_err = _disk_read_json_dict(root, en_rel)
        if en_cat is None:
            detail = f" ({en_err})" if en_err else ""
            problems.append(f"{en_rel}: missing or invalid JSON catalog{detail}.")
            continue
        if not en_cat:
            problems.append(f"{en_rel}: catalog is empty.")
            continue

        blank_en = sorted(k for k, v in en_cat.items() if not isinstance(v, str) or not v.strip())
        if blank_en:
            sample = ", ".join(blank_en[:5])
            if len(blank_en) > 5:
                sample += f" (+{len(blank_en) - 5} more)"
            problems.append(
                f"{en_rel} has empty or non-string translation value(s) for: {sample}."
            )

        for key in sorted(en_cat):
            prev_dir = seen_keys.get(key)
            if prev_dir is not None:
                problems.append(
                    f"{en_rel}: duplicate localization key '{key}' already defined in {prev_dir}/en.json."
                )
            else:
                seen_keys[key] = locales_dir

        for code in LOCALE_CODES:
            if code == "en":
                continue
            code_rel = f"{locales_dir}/{code}.json"
            _, loc_cat, loc_err = _disk_read_json_dict(root, code_rel)
            if loc_cat is None:
                detail = f" ({loc_err})" if loc_err else ""
                problems.append(f"{code_rel}: missing or invalid JSON catalog{detail}.")
                continue

            missing = sorted(
                k
                for k in en_cat
                if not isinstance(loc_cat.get(k), str) or not str(loc_cat.get(k)).strip()
            )
            if missing:
                sample = ", ".join(missing[:5])
                if len(missing) > 5:
                    sample += f" (+{len(missing) - 5} more)"
                problems.append(
                    f"{code_rel} is missing non-empty translations for English key(s): {sample}."
                )

            orphans = sorted(k for k in loc_cat if k not in en_cat)
            if orphans:
                sample = ", ".join(orphans[:5])
                if len(orphans) > 5:
                    sample += f" (+{len(orphans) - 5} more)"
                problems.append(
                    f"{code_rel} contains orphan key(s) absent from en.json: {sample}."
                )

            bad_placeholders = sorted(
                k
                for k, v in loc_cat.items()
                if k in en_cat
                and isinstance(v, str)
                and isinstance(en_cat.get(k), str)
                and _placeholders(v) != _placeholders(str(en_cat[k]))
            )
            if bad_placeholders:
                sample = ", ".join(bad_placeholders[:5])
                if len(bad_placeholders) > 5:
                    sample += f" (+{len(bad_placeholders) - 5} more)"
                problems.append(
                    f"{code_rel} has mismatched '{{placeholder}}' tokens vs en.json for key(s): {sample}."
                )

    return problems


def _git_duplicate_en_key_problems(root: Path, rev: str) -> list[str]:
    """Detect duplicate keys across all ``crates/*/locales/en.json`` at git revision ``rev``."""
    ls_proc = subprocess.run(
        ["git", "ls-tree", "-r", "--name-only", rev, "crates/"],
        cwd=root,
        check=False,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    if ls_proc.returncode != 0:
        return []
    excluded = load_excluded_crates(root)
    en_paths: list[str] = []
    for raw in ls_proc.stdout.splitlines():
        norm = raw.strip().replace("\\", "/")
        p = Path(norm)
        if len(p.parts) == 4 and p.parts[0] == "crates" and p.parts[2] == "locales" and p.name == "en.json":
            if any(norm.startswith(pref) for pref in excluded):
                continue
            en_paths.append(norm)

    seen_keys: dict[str, str] = {}
    problems: list[str] = []
    for rel in sorted(en_paths):
        exists, parsed, _ = _git_read_json_dict(root, rev, rel)
        if not exists or parsed is None:
            continue
        for key in sorted(parsed):
            prev = seen_keys.get(key)
            if prev is not None:
                problems.append(
                    f"{rel}: duplicate localization key '{key}' already defined in {prev}."
                )
            else:
                seen_keys[key] = rel
    return problems


def git_i18n_parity_problems(
    base_sha: str,
    head_sha: str,
    repo_root: Path | None = None,
) -> list[str]:
    """Check 19-locale parity for any ``crates/*/locales/*.json`` changed in ``base_sha...head_sha``."""
    root = (repo_root or Path.cwd()).resolve()
    mb_proc = subprocess.run(
        ["git", "merge-base", base_sha, head_sha],
        cwd=root,
        check=False,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    base_rev = mb_proc.stdout.strip() if mb_proc.returncode == 0 and mb_proc.stdout.strip() else base_sha

    diff_proc = subprocess.run(
        [
            "git",
            "diff",
            "--name-status",
            "-M",
            base_rev,
            head_sha,
            "--",
            "crates/*/locales/*.json",
        ],
        cwd=root,
        check=True,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    excluded = load_excluded_crates(root)
    touched_by_dir, old_path_by_head, unknown_problems = _parse_locale_diff_entries(
        diff_proc.stdout, excluded_prefixes=excluded
    )
    if not touched_by_dir and not unknown_problems:
        return []

    problems = list(unknown_problems)
    problems.extend(
        _evaluate_touched_locales(
            touched_by_dir,
            old_path_by_head,
            lambda rel: _git_read_json_dict(root, base_rev, rel),
            lambda rel: _git_read_json_dict(root, head_sha, rel),
        )
    )
    if any("en" in codes for codes in touched_by_dir.values()):
        problems.extend(_git_duplicate_en_key_problems(root, head_sha))
    return problems


def _resolve_default_base_rev(root: Path, base_sha: str | None) -> str:
    """Resolve ``merge-base`` for local ``--check-i18n`` runs, falling back cleanly to ``HEAD``."""
    candidates = [base_sha] if base_sha else ["origin/main", "main"]
    for cand in candidates:
        if not cand:
            continue
        mb = subprocess.run(
            ["git", "merge-base", cand, "HEAD"],
            cwd=root,
            check=False,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
        )
        if mb.returncode == 0 and mb.stdout.strip():
            return mb.stdout.strip()
        rev = subprocess.run(
            ["git", "rev-parse", "--verify", f"{cand}^{{commit}}"],
            cwd=root,
            check=False,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
        )
        if rev.returncode == 0 and rev.stdout.strip():
            return rev.stdout.strip()
    return "HEAD"


def working_tree_i18n_parity_problems(
    base_sha: str | None = None,
    repo_root: Path | None = None,
) -> list[str]:
    """Check 19-locale parity across uncommitted and branch changes in the working tree."""
    root = (repo_root or Path.cwd()).resolve()
    base_rev = _resolve_default_base_rev(root, base_sha)

    diff_proc = subprocess.run(
        [
            "git",
            "diff",
            "--name-status",
            "-M",
            base_rev,
            "--",
            "crates/*/locales/*.json",
        ],
        cwd=root,
        check=True,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    untracked_proc = subprocess.run(
        [
            "git",
            "ls-files",
            "--others",
            "--exclude-standard",
            "--",
            "crates/*/locales/*.json",
        ],
        cwd=root,
        check=True,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    combined_lines = list(diff_proc.stdout.splitlines())
    for untracked in untracked_proc.stdout.splitlines():
        if untracked.strip():
            combined_lines.append(f"A\t{untracked.strip()}")

    excluded = load_excluded_crates(root)
    touched_by_dir, old_path_by_head, unknown_problems = _parse_locale_diff_entries(
        "\n".join(combined_lines), excluded_prefixes=excluded
    )
    if not touched_by_dir and not unknown_problems:
        return []

    problems = list(unknown_problems)
    problems.extend(
        _evaluate_touched_locales(
            touched_by_dir,
            old_path_by_head,
            lambda rel: _git_read_json_dict(root, base_rev, rel),
            lambda rel: _disk_read_json_dict(root, rel),
        )
    )
    return problems


def git_changed_files(
    base_sha: str,
    head_sha: str,
    repo_root: Path | None = None,
) -> list[str]:
    """Return all file paths changed between two commits."""
    root = (repo_root or Path.cwd()).resolve()
    proc = subprocess.run(
        ["git", "diff", "--no-renames", "--name-only", "-z", f"{base_sha}...{head_sha}"],
        cwd=root,
        check=True,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    return [path for path in proc.stdout.split("\0") if path]


def _extract_h2_sections(
    body: str,
) -> tuple[list[str], list[tuple[str, list[str], bool]]]:
    """Split a Markdown PR body into preamble lines and level-2 heading sections.

    Each section entry is ``(heading_text, content_lines, has_fenced_code)``.
    HTML comments are stripped first, and fenced code blocks are respected so
    ``## `` lines inside code snippets never count as top-level headings.
    """
    cleaned = HTML_COMMENT_RE.sub("", body)
    preamble: list[str] = []
    sections: list[tuple[str, list[str], bool]] = []

    current_heading: str | None = None
    current_lines: list[str] = []
    current_has_fence = False

    in_fence = False
    fence_char = ""
    fence_len = 0

    for line in cleaned.splitlines():
        if not in_fence:
            fence_match = FENCE_OPEN_RE.match(line)
            if fence_match and not (
                fence_match.group(1)[0] == "`" and "`" in fence_match.group(2)
            ):
                in_fence = True
                fence_char = fence_match.group(1)[0]
                fence_len = len(fence_match.group(1))
                if current_heading is None:
                    preamble.append(line)
                else:
                    current_has_fence = True
                    current_lines.append(line)
                continue

            h2_match = H2_HEADING_RE.match(line)
            if h2_match:
                if current_heading is not None:
                    sections.append((current_heading, current_lines, current_has_fence))
                current_heading = h2_match.group(1).strip()
                current_lines = []
                current_has_fence = False
                continue

            if current_heading is None:
                preamble.append(line)
            else:
                current_lines.append(line)
        else:
            stripped = line.lstrip(" ")
            leading_spaces = len(line) - len(stripped)
            if (
                leading_spaces <= 3
                and stripped.startswith(fence_char * fence_len)
                and stripped.rstrip(" \t") == fence_char * len(stripped.rstrip(" \t"))
            ):
                in_fence = False
            if current_heading is None:
                preamble.append(line)
            else:
                current_lines.append(line)

    if current_heading is not None:
        sections.append((current_heading, current_lines, current_has_fence))

    return preamble, sections


def _readable_prose(lines: list[str]) -> str:
    """Flatten Markdown prose lines to measure substantive text content."""
    cleaned_lines: list[str] = []
    for raw in lines:
        line = raw.strip()
        if not line:
            continue
        line = re.sub(r"^(?:[-*+]|\d+\.)\s+", "", line)
        line = re.sub(r"^>\s*", "", line)
        if line:
            cleaned_lines.append(line)
    return " ".join(cleaned_lines)


def check_body(body: str) -> list[str]:
    """Validate that a PR body opens with a plain-language summary before technical details."""
    problems: list[str] = []
    preamble, sections = _extract_h2_sections(body)

    # Allow only optional leading blockquote notices (such as a Draft PR callout).
    non_blockquote_preamble = [
        line for line in preamble if line.strip() and not line.lstrip().startswith(">")
    ]
    if non_blockquote_preamble:
        problems.append(
            f"The PR body must start with '## {BODY_SUMMARY_HEADING}' before any other "
            "text or section (only an optional leading blockquote notice is allowed)."
        )

    if not sections or sections[0][0].casefold() != BODY_SUMMARY_HEADING.casefold():
        problems.append(
            f"The PR body must start with '## {BODY_SUMMARY_HEADING}' explaining what "
            f"changes for end users before '## {BODY_TECHNICAL_HEADING}'."
        )

    summary_idx: int | None = None
    technical_idx: int | None = None
    for idx, (heading, _, _) in enumerate(sections):
        lowered = heading.casefold()
        if lowered == BODY_SUMMARY_HEADING.casefold() and summary_idx is None:
            summary_idx = idx
        elif lowered == BODY_TECHNICAL_HEADING.casefold() and technical_idx is None:
            technical_idx = idx

    if summary_idx is not None:
        _, summary_lines, summary_has_fence = sections[summary_idx]
        if summary_has_fence:
            problems.append(
                f"'## {BODY_SUMMARY_HEADING}' must not contain fenced code blocks; "
                f"keep code snippets in '## {BODY_TECHNICAL_HEADING}'."
            )
        prose = _readable_prose(summary_lines)
        if len(prose) < BODY_SUMMARY_MIN_CHARS or len(prose.split()) < BODY_SUMMARY_MIN_WORDS:
            problems.append(
                f"'## {BODY_SUMMARY_HEADING}' must explain what changes for end users in "
                f"plain language (at least {BODY_SUMMARY_MIN_WORDS} words and "
                f"{BODY_SUMMARY_MIN_CHARS} characters outside HTML comments)."
            )

    if technical_idx is None:
        problems.append(
            f"The PR body must include a '## {BODY_TECHNICAL_HEADING}' section after "
            f"'## {BODY_SUMMARY_HEADING}'."
        )
    else:
        if summary_idx is not None and technical_idx < summary_idx:
            problems.append(
                f"'## {BODY_TECHNICAL_HEADING}' must come after '## {BODY_SUMMARY_HEADING}'."
            )
        _, technical_lines, _ = sections[technical_idx]
        tech_text = _readable_prose(technical_lines)
        if len(tech_text) < BODY_TECHNICAL_MIN_CHARS:
            problems.append(
                f"'## {BODY_TECHNICAL_HEADING}' must describe the technical change "
                f"(at least {BODY_TECHNICAL_MIN_CHARS} characters outside HTML comments)."
            )

    return problems


def check(
    title: str,
    head: str,
    base: str,
    rs_added: int | None = None,
    labels: Iterable[str] = (),
    body: str | None = None,
) -> list[str]:
    """Return every rule the pull request breaks (empty when it follows them)."""
    problems: list[str] = []
    types = ", ".join(TYPES)

    bot = head.startswith(BOT_PREFIXES)
    head_type = branch_type(head)
    if not bot and head_type is None:
        problems.append(
            f"Branch '{head}' must be named <type>/<short-kebab-description>, "
            f"for example 'fix/epic-login'. Types: {types}."
        )

    title_match = TITLE_RE.match(title)
    if title_match is None:
        problems.append(
            f"Title '{title}' must be '<type>(<scope>): <summary>' or '<type>: <summary>', "
            f"for example 'fix(epic): keep the session after a token refresh'. Types: {types}."
        )
    else:
        summary = title_match["summary"]
        if summary != summary.strip() or not summary.strip():
            problems.append("The title's summary must not start or end with spaces.")
        if summary.endswith("."):
            problems.append("The title's summary must not end with a period.")
        if summary[:1].isupper() and not summary.split(" ", 1)[0].isupper():
            problems.append(
                "The title's summary must start in lower case ('fix(epic): keep ...'); "
                "only an acronym in capitals (GOG, UI) may lead."
            )
        if head_type and title_match["type"] != head_type:
            problems.append(
                f"The title's type '{title_match['type']}' must match the branch's type "
                f"'{head_type}' ('{head}')."
            )

    if len(title) > TITLE_MAX:
        problems.append(f"The title is {len(title)} characters; keep it to {TITLE_MAX}.")

    if base != MAIN and branch_type(base) is None:
        problems.append(
            f"The base '{base}' must be '{MAIN}', or a convention-named branch when "
            "stacking pull requests. Work merged into any other branch never reaches main."
        )

    _ = (rs_added, labels)

    if not bot and body is not None:
        problems.extend(check_body(body))

    return problems


def _parse_labels(raw: str | None) -> list[str]:
    if not raw:
        return []
    return [part.strip() for part in raw.split(",") if part.strip()]


def _parse_bool(raw: str | None) -> bool:
    if not raw:
        return False
    return raw.strip().lower() in {"1", "true", "yes"}


def cargo_lock_package_count(lock_text: str) -> int:
    """Count external ``[[package]]`` entries (with ``source``) in ``Cargo.lock``.

    Workspace-local first-party crates omit ``source`` in ``Cargo.lock`` so
    splitting an internal crate never triggers a false third-party dependency
    review requirement.
    """
    try:
        data = tomllib.loads(lock_text)
        pkgs = data.get("package")
        if isinstance(pkgs, list):
            return sum(
                1
                for pkg in pkgs
                if isinstance(pkg, dict)
                and isinstance(pkg.get("source"), str)
                and bool(pkg["source"].strip())
            )
    except tomllib.TOMLDecodeError:
        pass
    return sum(1 for line in lock_text.splitlines() if line.strip().startswith("source = "))


def check_cargo_lock_growth(
    base_count: int,
    head_count: int,
    *,
    labels: Iterable[str] = (),
    bot: bool = False,
) -> list[str]:
    """Require the ``deps-approved`` label when a non-bot PR increases external Cargo.lock packages."""
    if bot or head_count <= base_count:
        return []
    if DEPS_APPROVED_LABEL in set(labels):
        return []
    delta = head_count - base_count
    return [
        f"Cargo.lock increased from {base_count} to {head_count} external packages (+{delta}). "
        f"Review the new transitive dependency tree and apply the '{DEPS_APPROVED_LABEL}' label."
    ]


def git_cargo_lock_problems(
    base_sha: str,
    head_sha: str,
    *,
    labels: Iterable[str] = (),
    bot: bool = False,
    repo_root: Path | None = None,
) -> list[str]:
    """Check whether ``Cargo.lock`` gained packages between ``base_sha`` and ``head_sha``."""
    if bot:
        return []
    root = (repo_root or Path.cwd()).resolve()
    mb_proc = subprocess.run(
        ["git", "merge-base", base_sha, head_sha],
        cwd=root,
        check=False,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    base_rev = mb_proc.stdout.strip() if mb_proc.returncode == 0 and mb_proc.stdout.strip() else base_sha
    diff_proc = subprocess.run(
        ["git", "diff", "--name-only", base_rev, head_sha, "--", "Cargo.lock"],
        cwd=root,
        check=False,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    if diff_proc.returncode != 0 or "Cargo.lock" not in diff_proc.stdout.splitlines():
        return []

    base_show = subprocess.run(
        ["git", "show", f"{base_rev}:Cargo.lock"],
        cwd=root,
        check=False,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    head_show = subprocess.run(
        ["git", "show", f"{head_sha}:Cargo.lock"],
        cwd=root,
        check=False,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    if base_show.returncode != 0 or head_show.returncode != 0:
        return []
    return check_cargo_lock_growth(
        cargo_lock_package_count(base_show.stdout),
        cargo_lock_package_count(head_show.stdout),
        labels=labels,
        bot=bot,
    )


def check_compat_corpus_immutability(
    name_status_output: str,
    existing_version_dirs: Iterable[str] = (),
) -> list[str]:
    """Reject modifications, deletions, or mutations of existing ``tests/compat_corpus/v*`` snapshots."""
    frozen_versions = {v.strip().strip("/") for v in existing_version_dirs if v.strip()}
    problems: list[str] = []
    for raw_line in name_status_output.splitlines():
        if not raw_line.strip():
            continue
        parts = raw_line.split("\t")
        status = parts[0].strip()
        if status.startswith(("R", "C")) and len(parts) >= 3:
            old_path = parts[1].strip().replace("\\", "/")
            new_path = parts[2].strip().replace("\\", "/")
            if status.startswith("R"):
                old_m = COMPAT_CORPUS_VERSION_RE.match(old_path)
                if old_m:
                    problems.append(
                        f"{old_path}: existing persistence snapshot under tests/compat_corpus/v* is immutable "
                        "and must not be renamed or removed; add a new version directory instead."
                    )
            new_m = COMPAT_CORPUS_VERSION_RE.match(new_path)
            if new_m and new_m.group(1) in frozen_versions:
                problems.append(
                    f"{new_path}: cannot add or overwrite files inside existing frozen snapshot "
                    f"directory tests/compat_corpus/{new_m.group(1)}/; create a new version directory instead."
                )
            continue

        if len(parts) < 2:
            continue
        path = parts[1].strip().replace("\\", "/")
        match = COMPAT_CORPUS_VERSION_RE.match(path)
        if not match:
            continue
        ver_dir = match.group(1)
        if status.startswith("A"):
            if ver_dir in frozen_versions:
                problems.append(
                    f"{path}: cannot add files into existing frozen snapshot directory "
                    f"tests/compat_corpus/{ver_dir}/; create a new version directory instead."
                )
        else:
            problems.append(
                f"{path}: existing persistence snapshot under tests/compat_corpus/v* is immutable "
                "and must not be modified or deleted; add a new version directory instead."
            )
    return problems


def git_compat_corpus_problems(
    base_sha: str,
    head_sha: str,
    *,
    repo_root: Path | None = None,
) -> list[str]:
    """Enforce immutability of existing snapshots in ``tests/compat_corpus/v*``."""
    root = (repo_root or Path.cwd()).resolve()
    mb_proc = subprocess.run(
        ["git", "merge-base", base_sha, head_sha],
        cwd=root,
        check=False,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    base_rev = mb_proc.stdout.strip() if mb_proc.returncode == 0 and mb_proc.stdout.strip() else base_sha

    diff_proc = subprocess.run(
        [
            "git",
            "diff",
            "--name-status",
            "-M",
            base_rev,
            head_sha,
            "--",
            "tests/compat_corpus",
        ],
        cwd=root,
        check=False,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    if diff_proc.returncode != 0 or not diff_proc.stdout.strip():
        return []

    tree_proc = subprocess.run(
        ["git", "ls-tree", "-d", "--name-only", base_rev, "tests/compat_corpus/"],
        cwd=root,
        check=False,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    existing_versions: set[str] = set()
    if tree_proc.returncode == 0:
        for line in tree_proc.stdout.splitlines():
            clean = line.strip().replace("\\", "/")
            if clean.startswith(COMPAT_CORPUS_PREFIX):
                sub = clean[len(COMPAT_CORPUS_PREFIX) :].split("/", 1)[0]
                if sub.startswith("v"):
                    existing_versions.add(sub)

    return check_compat_corpus_immutability(diff_proc.stdout, existing_versions)


def git_catalog_reuse_notices(
    base_sha: str,
    head_sha: str,
    *,
    repo_root: Path | None = None,
) -> list[str]:
    """Run advisory ``catalog.py suggest-diff`` on feature/store additions."""
    root = (repo_root or Path.cwd()).resolve()
    script_dir = str(Path(__file__).resolve().parent)
    if script_dir not in sys.path:
        sys.path.insert(0, script_dir)
    try:
        import catalog  # noqa: PLC0415
    except ImportError:
        return []
    return catalog.suggest_reuse_for_diff(root, base_sha=base_sha, head_sha=head_sha)


def main(argv: list[str]) -> int:
    env_rs_added = os.environ.get("PR_RS_ADDED")
    default_rs_added = int(env_rs_added) if env_rs_added and env_rs_added.strip() else None
    env_pr_number = os.environ.get("PR_NUMBER")
    default_pr_number = int(env_pr_number) if env_pr_number and env_pr_number.strip() else None

    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--title", default=os.environ.get("PR_TITLE"))
    parser.add_argument("--head", default=os.environ.get("PR_HEAD"))
    parser.add_argument("--base", default=os.environ.get("PR_BASE", MAIN))
    parser.add_argument("--rs-added", type=int, default=default_rs_added)
    parser.add_argument("--labels", default=os.environ.get("PR_LABELS", ""))
    parser.add_argument("--base-sha", default=os.environ.get("PR_BASE_SHA"))
    parser.add_argument("--head-sha", default=os.environ.get("PR_HEAD_SHA"))
    parser.add_argument("--body", default=os.environ.get("PR_BODY"))
    parser.add_argument("--body-file", type=Path, default=None)
    parser.add_argument("--draft", action="store_true", default=_parse_bool(os.environ.get("PR_DRAFT")))
    parser.add_argument("--check-i18n", action="store_true", help="Verify 19-locale i18n parity in the working tree.")
    parser.add_argument("--sync-large-pr-label", action="store_true")
    parser.add_argument(
        "--resolve-pr-by-sha",
        action="store_true",
        help="Resolve open PR number and branch from --head-sha (PR_HEAD_SHA) for workflow_run triggers.",
    )
    parser.add_argument("--repo", default=os.environ.get("GITHUB_REPOSITORY"))
    parser.add_argument("--pr-number", type=int, default=default_pr_number)
    parser.add_argument("--head-owner", default=os.environ.get("PR_HEAD_OWNER"))
    parser.add_argument("--api-url", default=os.environ.get("GITHUB_API_URL", "https://api.github.com"))
    args = parser.parse_args(argv)

    is_gha = bool(os.environ.get("GITHUB_ACTIONS"))
    err_prefix = "::error::" if is_gha else "error: "

    if args.check_i18n:
        all_problems = check_all_i18n_catalogs()
        wt_problems = working_tree_i18n_parity_problems(base_sha=args.base_sha)
        i18n_problems = list(dict.fromkeys([*all_problems, *wt_problems]))
        for problem in i18n_problems:
            print(f"{err_prefix}{problem}")
        if not i18n_problems:
            catalog_count = len(discover_locale_dirs(Path.cwd()))
            print(
                f"OK: 19-locale i18n catalog parity verified across {catalog_count} catalog(s)"
            )
        return 1 if i18n_problems else 0

    if args.sync_large_pr_label:
        token = os.environ.get("GITHUB_TOKEN", "").strip()
        pr_number = args.pr_number
        head_ref = args.head
        if head_ref and head_ref.startswith(BOT_PREFIXES):
            print(
                f"OK: large-pr label skipped-bot for '{head_ref}' "
                f"(0 added *.rs lines; threshold {RS_ADDED_MAX})"
            )
            return 0
        if args.resolve_pr_by_sha and not pr_number:
            if not args.repo or not args.head_sha or not token:
                parser.error(
                    "--resolve-pr-by-sha requires --repo (GITHUB_REPOSITORY), "
                    "--head-sha (PR_HEAD_SHA), and GITHUB_TOKEN"
                )
            resolved = resolve_open_pr_for_sha(
                repo=args.repo,
                head_sha=args.head_sha,
                token=token,
                head_owner=args.head_owner,
                head_branch=head_ref,
                api_url=args.api_url,
            )
            if resolved is None:
                print(
                    f"OK: no open pull request at head SHA {args.head_sha}; "
                    "skipping large-pr sync"
                )
                return 0
            pr_number, head_ref = resolved

        if not args.repo or not pr_number or not head_ref or not token:
            parser.error(
                "--sync-large-pr-label requires --repo (GITHUB_REPOSITORY), "
                "--pr-number (PR_NUMBER), --head (PR_HEAD), and GITHUB_TOKEN"
            )
        action, rs_added = sync_large_pr_label(
            repo=args.repo,
            pr_number=pr_number,
            head=head_ref,
            token=token,
            api_url=args.api_url,
        )
        print(
            f"OK: large-pr label {action} for #{pr_number} "
            f"({rs_added} added *.rs lines; threshold {RS_ADDED_MAX})"
        )
        return 0

    if args.title is None or args.head is None:
        parser.error("give --title and --head, or set PR_TITLE and PR_HEAD")

    body = args.body
    if args.body_file is not None:
        body = args.body_file.read_text(encoding="utf-8")

    rs_added = args.rs_added
    if rs_added is None and args.base_sha and args.head_sha:
        rs_added = git_rs_added(args.base_sha, args.head_sha)

    parsed_labels = _parse_labels(args.labels)
    problems = check(
        args.title,
        args.head,
        args.base,
        rs_added=rs_added,
        labels=parsed_labels,
        body=body,
    )

    bot = args.head.startswith(BOT_PREFIXES)
    warn_prefix = "::warning::" if is_gha else "warning: "
    notice_prefix = "::notice::" if is_gha else "notice: "
    for warning in check_large_pr(rs_added, bot=bot):
        print(f"{warn_prefix}{warning}")
    changed_files: list[str] = []
    if args.base_sha and args.head_sha:
        changed_files = git_changed_files(args.base_sha, args.head_sha)
    if not bot and args.base_sha and args.head_sha:
        problems.extend(git_i18n_parity_problems(args.base_sha, args.head_sha))
        if "Cargo.lock" in changed_files:
            problems.extend(
                git_cargo_lock_problems(
                    args.base_sha, args.head_sha, labels=parsed_labels, bot=bot
                )
            )
        for warning in git_large_rs_warnings(args.base_sha, args.head_sha):
            print(f"{warn_prefix}{warning}")
        if any(
            (p.startswith("crates/feature-") or p.startswith("crates/store-"))
            and p.endswith(".rs")
            for p in changed_files
        ):
            for note in git_catalog_reuse_notices(args.base_sha, args.head_sha):
                print(f"{notice_prefix}{note}")
    if args.base_sha and args.head_sha:
        if any(p.startswith(COMPAT_CORPUS_PREFIX) for p in changed_files):
            problems.extend(git_compat_corpus_problems(args.base_sha, args.head_sha))
        waiver = NO_VISUAL_CHANGE_LABEL in parsed_labels
        ui_problems = check_ui_screenshots(
            changed_files, body,
            labels=parsed_labels,
            approved=waiver and not args.draft and _waiver_approved(args.base_sha, args.head_sha),
        )
        if args.draft:
            for warning in ui_problems:
                print(f"{warn_prefix}{warning}")
        else:
            problems.extend(ui_problems)

    for problem in problems:
        # GitHub shows ::error lines as annotations on the run.
        print(f"{err_prefix}{problem}")
    if not problems:
        print(f"OK: '{args.title}' from '{args.head}' into '{args.base}'")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
