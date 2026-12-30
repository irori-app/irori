"""Tests for pr_rules.py: python3 -m unittest discover -s .github/scripts"""

from contextlib import redirect_stdout
import io
import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest import mock

import pr_rules
from pr_rules import (
    DEPS_APPROVED_LABEL,
    LARGE_PR_LABEL,
    LARGE_RS_WARN_LINES,
    LOCALE_CODES,
    RS_ADDED_MAX,
    cargo_lock_package_count,
    check,
    check_body,
    check_cargo_lock_growth,
    check_compat_corpus_immutability,
    check_i18n_catalog_parity,
    check_large_pr,
    check_large_rs_files,
    git_cargo_lock_problems,
    git_compat_corpus_problems,
    git_i18n_parity_problems,
    is_ui_path,
    main,
    resolve_open_pr_for_sha,
    rs_added_from_numstat,
    rs_added_from_pr_files,
    sync_large_pr_label,
    working_tree_i18n_parity_problems,
)

VALID_BODY = """## Plain-language summary

Fixes an issue where scrolling the library left the filter menu floating in place.

## Technical details

Updated `crates/feature-library/src/filters_panel.rs` to dismiss on virtual list scroll events.
"""


class PullRequestRules(unittest.TestCase):
    def ok(self, title, head, base="main", **kwargs):
        self.assertEqual(check(title, head, base, **kwargs), [], (title, head, base, kwargs))

    def broken(self, title, head, base="main", count=1, **kwargs):
        problems = check(title, head, base, **kwargs)
        self.assertEqual(len(problems), count, problems)

    def test_conventional_names_pass(self):
        self.ok("fix(sign-in): open the window without the helper", "fix/in-app-sign-in")
        self.ok("feat: add a login command", "feat/cli-login")
        self.ok("feat(ui)!: replace the sidebar", "feat/new-sidebar")
        self.ok("docs: add AGENTS.md", "docs/agents-md")
        self.ok("i18n(manage): translate the login dialog", "i18n/login-dialog")
        self.ok("build: update wry to 0.54", "build/wry-0.54")
        self.ok("fix(store-epic): keep the session", "fix/epic-session")
        self.ok("fix: drop GOG duplicates", "fix/gog-duplicates")

    def test_branch_needs_a_type_and_kebab_name(self):
        self.broken("fix: x", "claude/translucency")
        self.broken("fix: x", "fix-login")
        self.broken("fix: x", "fix/Login_Page")
        self.broken("fix: x", "feature/login", count=1)

    def test_title_needs_a_conventional_header(self):
        self.broken("Fix the login", "fix/login")
        self.broken("fix:no space", "fix/login")
        self.broken("fix(Epic): keep it", "fix/login")
        self.broken("fixed: keep it", "fix/login")

    def test_summary_style(self):
        self.broken("fix: keep the session.", "fix/login")
        self.broken("fix: Keep the session", "fix/login")
        self.broken("fix: " + "x" * 80, "fix/login")

    def test_types_must_match(self):
        self.broken("feat: add login", "fix/login")

    def test_base_is_main_or_a_stacked_branch(self):
        self.ok("fix: keep it", "fix/login", base="feat/cli-login")
        self.broken("fix: keep it", "fix/login", base="codex/macos-windows-support")

    def test_bots_are_exempt_from_branch_body_and_diff_size_rules(self):
        self.ok("build(deps): bump serde from 1.0.1 to 1.0.2", "dependabot/cargo/serde-1.0.2")
        self.ok(
            "build(deps): bump serde from 1.0.1 to 1.0.2",
            "dependabot/cargo/serde-1.0.2",
            rs_added=RS_ADDED_MAX + 1000,
            body="Bumps serde from 1.0.1 to 1.0.2.",
        )

    def test_rust_diff_size_is_non_blocking_advisory(self):
        self.assertEqual(RS_ADDED_MAX, 1000)
        self.ok("feat: add feature", "feat/small-feature", rs_added=RS_ADDED_MAX)
        self.ok("feat: add feature", "feat/large-feature", rs_added=RS_ADDED_MAX + 1)
        self.assertEqual(check_large_pr(RS_ADDED_MAX), [])
        warnings = check_large_pr(RS_ADDED_MAX + 1)
        self.assertEqual(len(warnings), 1, warnings)
        self.assertIn(LARGE_PR_LABEL, warnings[0])
        self.assertEqual(check_large_pr(RS_ADDED_MAX + 1, bot=True), [])

        buf = io.StringIO()
        with redirect_stdout(buf):
            rc = main([
                "--title", "feat: add large feature",
                "--head", "feat/large-feature",
                "--rs-added", str(RS_ADDED_MAX + 1),
            ])
        self.assertEqual(rc, 0)
        self.assertIn("warning:", buf.getvalue())
        self.assertIn(LARGE_PR_LABEL, buf.getvalue())
        self.assertIn("OK:", buf.getvalue())

    def test_rs_added_from_pr_files_skips_non_rs_and_excluded_crates(self):
        files = [
            {"filename": "crates/core/src/lib.rs", "additions": 900},
            {"filename": "crates/gpui-pre-linux/src/client.rs", "additions": 4000},
            {"filename": "README.md", "additions": 2000},
            {"filename": "crates/services/src/lib.rs", "additions": 700},
        ]
        self.assertEqual(
            rs_added_from_pr_files(files, excluded_prefixes=("crates/gpui-pre-linux",)),
            1600,
        )

    def test_sync_large_pr_label_adds_keeps_removes_and_skips_bots(self):
        self.assertEqual(
            sync_large_pr_label(
                repo="irori-app/irori",
                pr_number=42,
                head="dependabot/cargo/serde-1.0.2",
                token="test-token",
            ),
            ("skipped-bot", 0),
        )

        # Adds label when over threshold and not yet present.
        calls: list[tuple[str, str]] = []

        def fake_request(url, *, token, method="GET", payload=None):
            calls.append((method, url))
            if method == "POST" and url.endswith("/labels") and "/issues/" not in url:
                return 422, {"message": "already_exists"}, None
            return 200, [], None

        with (
            mock.patch.object(pr_rules, "load_excluded_crates", return_value=()),
            mock.patch.object(
                pr_rules,
                "_github_api_get_all",
                side_effect=[
                    [{"filename": "crates/core/src/lib.rs", "additions": RS_ADDED_MAX + 10}],
                    [],
                ],
            ),
            mock.patch.object(pr_rules, "_github_api_request", side_effect=fake_request),
        ):
            action, rs_added = sync_large_pr_label(
                repo="irori-app/irori",
                pr_number=42,
                head="feat/big-change",
                token="test-token",
            )
        self.assertEqual((action, rs_added), ("added", RS_ADDED_MAX + 10))
        self.assertEqual(
            calls,
            [
                ("POST", "https://api.github.com/repos/irori-app/irori/labels"),
                ("POST", "https://api.github.com/repos/irori-app/irori/issues/42/labels"),
            ],
        )

        # Keeps label without writing when already present.
        with (
            mock.patch.object(pr_rules, "load_excluded_crates", return_value=()),
            mock.patch.object(
                pr_rules,
                "_github_api_get_all",
                side_effect=[
                    [{"filename": "crates/core/src/lib.rs", "additions": RS_ADDED_MAX + 10}],
                    [{"name": LARGE_PR_LABEL}],
                ],
            ),
            mock.patch.object(pr_rules, "_github_api_request") as mocked_req,
        ):
            action, rs_added = sync_large_pr_label(
                repo="irori-app/irori",
                pr_number=42,
                head="feat/big-change",
                token="test-token",
            )
        self.assertEqual((action, rs_added), ("kept", RS_ADDED_MAX + 10))
        mocked_req.assert_not_called()

        # Removes label when PR shrinks back to threshold or below.
        with (
            mock.patch.object(pr_rules, "load_excluded_crates", return_value=()),
            mock.patch.object(
                pr_rules,
                "_github_api_get_all",
                side_effect=[
                    [{"filename": "crates/core/src/lib.rs", "additions": RS_ADDED_MAX}],
                    [{"name": LARGE_PR_LABEL}],
                ],
            ),
            mock.patch.object(
                pr_rules,
                "_github_api_request",
                return_value=(200, None, None),
            ) as mocked_del,
        ):
            action, rs_added = sync_large_pr_label(
                repo="irori-app/irori",
                pr_number=42,
                head="feat/big-change",
                token="test-token",
            )
        self.assertEqual((action, rs_added), ("removed", RS_ADDED_MAX))
        mocked_del.assert_called_once()
        self.assertEqual(mocked_del.call_args.kwargs["method"], "DELETE")

    def test_resolve_open_pr_for_sha_handles_fork_prs_and_superseded_shas(self):
        # Fork PR via workflow_run: PR_NUMBER is empty, resolved by head_owner:head_branch + sha.
        with mock.patch.object(
            pr_rules,
            "_github_api_get_all",
            return_value=[
                {
                    "number": 799,
                    "head": {"sha": "deadbeef1234", "ref": "feat/fork-ui"},
                }
            ],
        ) as mocked_get:
            resolved = resolve_open_pr_for_sha(
                repo="irori-app/irori",
                head_sha="deadbeef1234",
                token="test-token",
                head_owner="contributor",
                head_branch="feat/fork-ui",
            )
        self.assertEqual(resolved, (799, "feat/fork-ui"))
        mocked_get.assert_called_once_with(
            "https://api.github.com/repos/irori-app/irori/pulls?state=open&head=contributor:feat%2Ffork-ui&per_page=100",
            token="test-token",
        )

        # Superseded or closed PR returns None and CLI exits 0 cleanly without error.
        with (
            mock.patch.dict("os.environ", {"GITHUB_TOKEN": "test-token", "PR_NUMBER": ""}),
            mock.patch.object(pr_rules, "_github_api_get_all", return_value=[]),
            redirect_stdout(io.StringIO()) as buf,
        ):
            rc = main([
                "--sync-large-pr-label",
                "--resolve-pr-by-sha",
                "--repo", "irori-app/irori",
                "--head", "feat/fork-ui",
                "--head-owner", "contributor",
                "--head-sha", "stale0000",
            ])
        self.assertEqual(rc, 0)
        self.assertIn("no open pull request at head SHA stale0000", buf.getvalue())

    def test_rs_added_from_numstat_ignores_binary_entries(self):
        sample = "120\t5\tcrates/core/src/lib.rs\n-\t-\tassets/icon.bin\n30\t10\tcrates/ui/src/lib.rs\n"
        self.assertEqual(rs_added_from_numstat(sample), 150)

    def test_body_valid_plain_language_then_technical(self):
        self.ok("fix(library): close filters on scroll", "fix/filters-scroll", body=VALID_BODY)

    def test_body_allows_optional_leading_draft_blockquote(self):
        draft_body = "> **Draft PR**: waiting on hardware verification.\n\n" + VALID_BODY
        self.assertEqual(check_body(draft_body), [])

    def test_body_allows_code_fences_in_technical_details_including_hashes(self):
        body = (
            "## Plain-language summary\n\n"
            "Makes store refresh faster and shows an explicit offline banner when disconnected.\n\n"
            "## Technical details\n\n"
            "```markdown\n"
            "## Fake heading inside code block\n"
            "```\n\n"
            "Updated `crates/services/src/games.rs`.\n"
        )
        self.assertEqual(check_body(body), [])

    def test_body_rejects_empty_or_template_comments_only(self):
        template_only = (
            "## Plain-language summary\n\n"
            "<!-- Start with 2 to 4 plain sentences. -->\n\n"
            "## Technical details\n\n"
            "<!-- Why this approach. -->\n"
        )
        problems = check_body(template_only)
        self.assertEqual(len(problems), 2, problems)
        self.assertTrue(any("Plain-language summary" in p for p in problems))
        self.assertTrue(any("Technical details" in p for p in problems))

    def test_body_rejects_technical_details_before_plain_language(self):
        swapped = (
            "## Technical details\n\n"
            "Refactored `crates/core/src/settings.rs` into submodules.\n\n"
            "## Plain-language summary\n\n"
            "Reorganizes internal settings code without changing how Irori looks or behaves.\n"
        )
        problems = check_body(swapped)
        self.assertTrue(any("must start with '## Plain-language summary'" in p for p in problems))
        self.assertTrue(any("must come after" in p for p in problems))

    def test_body_rejects_code_fences_inside_plain_language_summary(self):
        with_code = (
            "## Plain-language summary\n\n"
            "Updates the game launch pipeline for Linux users:\n\n"
            "```rust\n"
            "let x = 1;\n"
            "```\n\n"
            "## Technical details\n\n"
            "Updated `crates/runtime/src/lib.rs` to handle missing paths.\n"
        )
        problems = check_body(with_code)
        self.assertEqual(len(problems), 1, problems)
        self.assertIn("fenced code blocks", problems[0])

    def test_body_rejects_non_blockquote_text_before_plain_language_summary(self):
        body = "Random intro paragraph.\n\n" + VALID_BODY
        problems = check_body(body)
        self.assertEqual(len(problems), 1, problems)
        self.assertIn("before any other text", problems[0])

    def test_body_rejects_missing_technical_details(self):
        body = (
            "## Plain-language summary\n\n"
            "Improves controller focus wrapping on the Big Picture home shelves.\n"
        )
        problems = check_body(body)
        self.assertEqual(len(problems), 1, problems)
        self.assertIn("Technical details", problems[0])

    def test_cli_body_file_validates_pr_body(self):
        with tempfile.TemporaryDirectory() as tmp:
            body_path = Path(tmp) / "body.md"
            body_path.write_text(VALID_BODY, encoding="utf-8")
            buf = io.StringIO()
            with redirect_stdout(buf):
                rc = main([
                    "--title", "fix(library): close filters on scroll",
                    "--head", "fix/filters-scroll",
                    "--body-file", str(body_path),
                ])
            self.assertEqual(rc, 0)
            self.assertIn("OK:", buf.getvalue())

            body_path.write_text("## Technical details\n\nOnly technical text here.\n", encoding="utf-8")
            buf_bad = io.StringIO()
            with redirect_stdout(buf_bad):
                rc_bad = main([
                    "--title", "fix(library): close filters on scroll",
                    "--head", "fix/filters-scroll",
                    "--body-file", str(body_path),
                ])
            self.assertEqual(rc_bad, 1)
            self.assertIn("Plain-language summary", buf_bad.getvalue())

    def test_large_rs_file_advisory_warnings(self):
        warnings = check_large_rs_files({
            "crates/core/src/small.rs": LARGE_RS_WARN_LINES,
            "crates/core/src/big.rs": LARGE_RS_WARN_LINES + 1,
        })
        self.assertEqual(len(warnings), 1, warnings)
        self.assertIn("crates/core/src/big.rs", warnings[0])
        self.assertIn("AGENTS.md", warnings[0])

    def test_is_ui_path_classification(self):
        self.assertTrue(is_ui_path("crates/ui/src/theme.rs"))
        self.assertTrue(is_ui_path("crates/feature-library/src/view.rs"))
        self.assertTrue(is_ui_path("crates/irori/src/shell.rs"))
        self.assertTrue(is_ui_path("website/src/views/Home.astro"))
        self.assertFalse(is_ui_path("crates/core/src/settings.rs"))
        self.assertFalse(is_ui_path("crates/feature-library/locales/en.json"))
        self.assertFalse(is_ui_path("docs/ARCHITECTURE.md"))

    def test_rs_added_from_numstat_skips_excluded_vendored_crates(self):
        numstat = "\n".join([
            "45\t2\tcrates/core/src/lib.rs",
            "6700\t0\tcrates/gpui-pre-linux/src/linux/wayland/client.rs",
            "120\t5\tcrates/gpui-pre-windows/src/window.rs",
            "30\t1\tcrates/services/src/lib.rs",
        ])
        self.assertEqual(
            rs_added_from_numstat(
                numstat,
                excluded_prefixes=("crates/gpui-pre-linux", "crates/gpui-pre-windows"),
            ),
            75,
        )

    def test_check_i18n_catalog_parity_enforces_all_19_locales_and_placeholders(self):
        base_en = {
            "game.legacy_only_en": "Legacy English text",
            "game.keep": "Play {title}",
            "game.obsolete": "Old label",
        }
        head_en = {
            "game.legacy_only_en": "Legacy English text",
            "game.keep": "Launch {title}",
            "game.added": "Installed {count} DLC",
        }
        catalogs = {"en": head_en}
        for code in LOCALE_CODES:
            if code == "en":
                continue
            # Untouched legacy_only_en may remain absent without failing this PR.
            catalogs[code] = {
                "game.keep": f"[{code}] Launch {{title}}",
                "game.added": f"[{code}] Installed {{count}} DLC",
            }
        self.assertEqual(
            check_i18n_catalog_parity("crates/feature-game/locales", base_en, catalogs),
            [],
        )

        # Missing new key in pt_BR, blank modified key in ja, orphan removed key in de, bad placeholder in fr.
        broken = {code: dict(cat) for code, cat in catalogs.items()}
        del broken["pt_BR"]["game.added"]
        broken["ja"]["game.keep"] = "   "
        broken["de"]["game.obsolete"] = "Alt"
        broken["fr"]["game.added"] = "[fr] Installed {num} DLC"

        problems = check_i18n_catalog_parity("crates/feature-game/locales", base_en, broken)
        joined = "\n".join(problems)
        self.assertIn("pt_BR.json is missing non-empty translations for touched English key(s): game.added", joined)
        self.assertIn("ja.json is missing non-empty translations for touched English key(s): game.keep", joined)
        self.assertIn("de.json still contains key(s) removed from en.json: game.obsolete", joined)
        self.assertIn("fr.json has mismatched '{placeholder}' tokens vs en.json for key(s): game.added", joined)

    def test_check_i18n_catalog_parity_rejects_english_prose_stubs_in_non_latin_locales(self):
        base_en = {}
        head_en = {
            "game.tip": "Select bundled installers found inside the game folder.",
            "game.brand": "Steam Linux Runtime",
            "game.env": "PROTON_ENABLE_NVAPI=1 MANGOHUD=1",
            "game.regex_placeholder": r"^emu-.*win64\.zip$",
            "game.path.placeholder": "~/.var/app/<app-id>",
        }
        catalogs = {"en": head_en}
        for code in LOCALE_CODES:
            if code == "en":
                continue
            catalogs[code] = {
                "game.tip": f"[{code}] translated tip",
                "game.brand": "Steam Linux Runtime",
                "game.env": "PROTON_ENABLE_NVAPI=1 MANGOHUD=1",
                "game.regex_placeholder": r"^emu-.*win64\.zip$",
                "game.path.placeholder": "~/.var/app/<app-id>",
            }
        # Legitimate brand and env-var strings may match English verbatim in non-Latin locales.
        self.assertEqual(
            check_i18n_catalog_parity("crates/feature-game/locales", base_en, catalogs),
            [],
        )

        # Copying English prose verbatim into ja and ru must fail.
        broken = {code: dict(cat) for code, cat in catalogs.items()}
        broken["ja"]["game.tip"] = head_en["game.tip"]
        broken["ru"]["game.tip"] = head_en["game.tip"]
        problems = check_i18n_catalog_parity("crates/feature-game/locales", base_en, broken)
        joined = "\n".join(problems)
        self.assertIn("ja.json copies English prose verbatim for touched key(s): game.tip", joined)
        self.assertIn("ru.json copies English prose verbatim for touched key(s): game.tip", joined)
        self.assertEqual(len(problems), 2)

    def test_git_i18n_parity_problems_with_real_git_commits(self):
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            subprocess.run(["git", "init", "-q"], cwd=repo, check=True)
            subprocess.run(["git", "config", "user.email", "test@irori.app"], cwd=repo, check=True)
            subprocess.run(["git", "config", "user.name", "Test"], cwd=repo, check=True)

            loc_dir = repo / "crates/ui/locales"
            loc_dir.mkdir(parents=True)
            for code in LOCALE_CODES:
                (loc_dir / f"{code}.json").write_text(
                    json.dumps({"ui.ok": "OK"}, indent=2) + "\n",
                    encoding="utf-8",
                )
            subprocess.run(["git", "add", "."], cwd=repo, check=True)
            subprocess.run(["git", "commit", "-q", "-m", "init"], cwd=repo, check=True)
            base_sha = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=repo, text=True).strip()

            # Add a key only to en.json -> must fail across the 18 non-English locales.
            (loc_dir / "en.json").write_text(
                json.dumps({"ui.ok": "OK", "ui.cancel": "Cancel"}, indent=2) + "\n",
                encoding="utf-8",
            )
            subprocess.run(["git", "add", "."], cwd=repo, check=True)
            subprocess.run(["git", "commit", "-q", "-m", "partial i18n"], cwd=repo, check=True)
            bad_sha = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=repo, text=True).strip()

            problems = git_i18n_parity_problems(base_sha, bad_sha, repo_root=repo)
            self.assertEqual(len(problems), 18, problems)
            self.assertTrue(all("ui.cancel" in p for p in problems))

            # Update the remaining 18 locales -> must pass cleanly.
            for code in LOCALE_CODES:
                if code == "en":
                    continue
                (loc_dir / f"{code}.json").write_text(
                    json.dumps({"ui.ok": "OK", "ui.cancel": f"Cancel ({code})"}, indent=2) + "\n",
                    encoding="utf-8",
                )
            subprocess.run(["git", "add", "."], cwd=repo, check=True)
            subprocess.run(["git", "commit", "-q", "-m", "complete i18n"], cwd=repo, check=True)
            good_sha = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=repo, text=True).strip()

            self.assertEqual(git_i18n_parity_problems(base_sha, good_sha, repo_root=repo), [])

    def test_git_i18n_parity_handles_renames_non_en_regressions_duplicates_and_utf8(self):
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            subprocess.run(["git", "init", "-q"], cwd=repo, check=True)
            subprocess.run(["git", "config", "user.email", "test@irori.app"], cwd=repo, check=True)
            subprocess.run(["git", "config", "user.name", "Test"], cwd=repo, check=True)

            old_dir = repo / "crates/feature-old/locales"
            old_dir.mkdir(parents=True)
            (old_dir / "en.json").write_text(
                json.dumps({"old.legacy": "Legacy only", "old.play": "Play {title}"}, indent=2) + "\n",
                encoding="utf-8",
            )
            for code in LOCALE_CODES:
                if code == "en":
                    continue
                sample = "再生 {title}" if code == "ja" else f"[{code}] Play {{title}}"
                (old_dir / f"{code}.json").write_text(
                    json.dumps({"old.play": sample}, indent=2, ensure_ascii=False) + "\n",
                    encoding="utf-8",
                )
            subprocess.run(["git", "add", "."], cwd=repo, check=True)
            subprocess.run(["git", "commit", "-q", "-m", "init"], cwd=repo, check=True)
            base_sha = subprocess.check_output(
                ["git", "rev-parse", "HEAD"], cwd=repo, text=True, encoding="utf-8"
            ).strip()

            # Pure git mv must preserve legacy untranslated allowance without false failures.
            subprocess.run(["git", "mv", "crates/feature-old", "crates/feature-new"], cwd=repo, check=True)
            subprocess.run(["git", "commit", "-q", "-m", "rename crate"], cwd=repo, check=True)
            mv_sha = subprocess.check_output(
                ["git", "rev-parse", "HEAD"], cwd=repo, text=True, encoding="utf-8"
            ).strip()
            self.assertEqual(git_i18n_parity_problems(base_sha, mv_sha, repo_root=repo), [])

            # Non-en regressions without touching en.json: duplicate key in de, invalid UTF-8 in fr, dropped key in it.
            new_dir = repo / "crates/feature-new/locales"
            (new_dir / "de.json").write_text(
                '{\n  "old.play": "Spielen {title}",\n  "old.play": "Nochmal {title}"\n}\n',
                encoding="utf-8",
            )
            (new_dir / "fr.json").write_bytes(b'{"old.play": "\xff\xfe"}')
            (new_dir / "it.json").write_text(
                json.dumps({"old.orphan": "Orfano", "old.legacy": "   "}, indent=2) + "\n",
                encoding="utf-8",
            )
            subprocess.run(["git", "add", "."], cwd=repo, check=True)
            subprocess.run(["git", "commit", "-q", "-m", "break non-en"], cwd=repo, check=True)
            broken_sha = subprocess.check_output(
                ["git", "rev-parse", "HEAD"], cwd=repo, text=True, encoding="utf-8"
            ).strip()

            probs = git_i18n_parity_problems(mv_sha, broken_sha, repo_root=repo)
            joined = "\n".join(probs)
            self.assertIn("de.json: missing or invalid JSON catalog (duplicate JSON key(s): old.play)", joined)
            self.assertIn("fr.json: missing or invalid JSON catalog (invalid UTF-8", joined)
            self.assertIn("it.json has empty or non-string translation value(s) for: old.legacy", joined)
            self.assertIn("it.json contains orphan key(s) absent from en.json: old.orphan", joined)
            self.assertIn("it.json dropped existing translation(s) still in en.json: old.play", joined)

    def test_working_tree_check_i18n_cli_and_missing_locale_files(self):
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            subprocess.run(["git", "init", "-q"], cwd=repo, check=True)
            subprocess.run(["git", "config", "user.email", "test@irori.app"], cwd=repo, check=True)
            subprocess.run(["git", "config", "user.name", "Test"], cwd=repo, check=True)
            (repo / "README.md").write_text("# Test\n", encoding="utf-8")
            subprocess.run(["git", "add", "."], cwd=repo, check=True)
            subprocess.run(["git", "commit", "-q", "-m", "init"], cwd=repo, check=True)

            # Untracked new crate en.json without the other 18 files must fail (even with no origin/main ref).
            loc_dir = repo / "crates/new-ui/locales"
            loc_dir.mkdir(parents=True)
            (loc_dir / "en.json").write_text(
                json.dumps({"new.hello": "Hello {user}"}, indent=2) + "\n",
                encoding="utf-8",
            )
            wt_probs = working_tree_i18n_parity_problems(repo_root=repo)
            self.assertEqual(len(wt_probs), 18, wt_probs)

            for code in LOCALE_CODES:
                if code == "en":
                    continue
                val = "こんにちは {user}" if code == "ja" else f"[{code}] Hello {{user}}"
                (loc_dir / f"{code}.json").write_text(
                    json.dumps({"new.hello": val}, indent=2, ensure_ascii=False) + "\n",
                    encoding="utf-8",
                )
            self.assertEqual(working_tree_i18n_parity_problems(repo_root=repo), [])

            buf = io.StringIO()
            with mock.patch.object(Path, "cwd", return_value=repo), redirect_stdout(buf):
                rc = main(["--check-i18n"])
            self.assertEqual(rc, 0)
            self.assertIn("OK: 19-locale i18n catalog parity verified", buf.getvalue())

            # Auto-discovery rejects duplicate keys across two separate crate catalogs.
            other_dir = repo / "crates/feature-other/locales"
            other_dir.mkdir(parents=True)
            for code in LOCALE_CODES:
                val = "こんにちは {user}" if code == "ja" else f"[{code}] Hello {{user}}"
                (other_dir / f"{code}.json").write_text(
                    json.dumps({"new.hello": val}, indent=2, ensure_ascii=False) + "\n",
                    encoding="utf-8",
                )
            dup_buf = io.StringIO()
            with mock.patch.object(Path, "cwd", return_value=repo), redirect_stdout(dup_buf):
                rc = main(["--check-i18n"])
            self.assertEqual(rc, 1)
            self.assertIn("duplicate localization key 'new.hello'", dup_buf.getvalue())

            # PR diff parity check (`git_i18n_parity_problems`) also blocks cross-crate duplicates.
            base_sha = subprocess.check_output(
                ["git", "rev-parse", "HEAD"], cwd=repo, text=True
            ).strip()
            subprocess.run(["git", "add", "."], cwd=repo, check=True)
            subprocess.run(["git", "commit", "-q", "-m", "dup catalogs"], cwd=repo, check=True)
            head_sha = subprocess.check_output(
                ["git", "rev-parse", "HEAD"], cwd=repo, text=True
            ).strip()
            git_dup_probs = git_i18n_parity_problems(base_sha, head_sha, repo_root=repo)
            self.assertTrue(
                any("duplicate localization key 'new.hello'" in p for p in git_dup_probs),
                git_dup_probs,
            )

            # Empty en.json and intra-file duplicate keys are also rejected by `--check-i18n`.
            empty_dir = repo / "crates/feature-empty/locales"
            empty_dir.mkdir(parents=True)
            for code in LOCALE_CODES:
                (empty_dir / f"{code}.json").write_text("{}\n", encoding="utf-8")
            (other_dir / "en.json").write_text(
                '{\n  "other.a": "One",\n  "other.a": "Two"\n}\n',
                encoding="utf-8",
            )
            edge_buf = io.StringIO()
            with mock.patch.object(Path, "cwd", return_value=repo), redirect_stdout(edge_buf):
                rc = main(["--check-i18n"])
            self.assertEqual(rc, 1)
            self.assertIn("crates/feature-empty/locales/en.json: catalog is empty.", edge_buf.getvalue())
            self.assertIn("duplicate JSON key(s): other.a", edge_buf.getvalue())

    def test_cargo_lock_growth_requires_deps_approved_label(self):
        src = 'source = "registry+https://github.com/rust-lang/crates.io-index"\n'
        lock_v1 = f'version = 4\n\n[[package]]\nname = "a"\nversion = "1.0.0"\n{src}'
        lock_local_only = lock_v1 + '\n[[package]]\nname = "irori-local"\nversion = "1.7.1"\n'
        lock_v2 = lock_local_only + f'\n[[package]]\nname = "b"\nversion = "1.0.0"\n{src}'
        self.assertEqual(cargo_lock_package_count(lock_v1), 1)
        # Adding workspace-local crates (no `source`) does not increase the external count.
        self.assertEqual(cargo_lock_package_count(lock_local_only), 1)
        self.assertEqual(cargo_lock_package_count(lock_v2), 2)

        # Growth without label fails.
        probs = check_cargo_lock_growth(1, 2, labels=(), bot=False)
        self.assertEqual(len(probs), 1)
        self.assertIn(DEPS_APPROVED_LABEL, probs[0])

        # Growth with deps-approved label passes.
        self.assertEqual(check_cargo_lock_growth(1, 2, labels=(DEPS_APPROVED_LABEL,), bot=False), [])

        # Same count, decrease, and bot PRs pass without label.
        self.assertEqual(check_cargo_lock_growth(2, 2, labels=(), bot=False), [])
        self.assertEqual(check_cargo_lock_growth(2, 1, labels=(), bot=False), [])
        self.assertEqual(check_cargo_lock_growth(1, 5, labels=(), bot=True), [])

    def test_compat_corpus_immutability_and_git_checks(self):
        # Adding or copying into a brand-new version directory is allowed.
        self.assertEqual(
            check_compat_corpus_immutability(
                "A\ttests/compat_corpus/v1_7_0/settings.json\n"
                "C100\ttests/compat_corpus/v1_6_8/settings.json\ttests/compat_corpus/v1_7_0/settings_copy.json\n",
                existing_version_dirs=("v1_6_8",),
            ),
            [],
        )
        # Modifying, deleting, renaming, copying into, or adding into an existing frozen version dir fails.
        probs = check_compat_corpus_immutability(
            "M\ttests/compat_corpus/v1_6_8/settings.json\n"
            "D\ttests/compat_corpus/v1_6_8/library.json\n"
            "R100\ttests/compat_corpus/v1_6_8/old.json\ttests/compat_corpus/v1_6_8/new.json\n"
            "C100\ttests/compat_corpus/v1_6_8/a.json\ttests/compat_corpus/v1_6_8/b.json\n"
            "A\ttests/compat_corpus/v1_6_8/extra.json\n",
            existing_version_dirs=("v1_6_8",),
        )
        self.assertGreaterEqual(len(probs), 5, probs)

        # Real git commit check for Cargo.lock growth and compat_corpus immutability.
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            env = {
                **subprocess.os.environ,
                "GIT_AUTHOR_NAME": "Test",
                "GIT_AUTHOR_EMAIL": "test@example.com",
                "GIT_COMMITTER_NAME": "Test",
                "GIT_COMMITTER_EMAIL": "test@example.com",
            }
            def git(*args):
                return subprocess.run(
                    ["git", *args], cwd=repo, env=env, check=True, capture_output=True, text=True
                ).stdout.strip()

            src = 'source = "registry+https://github.com/rust-lang/crates.io-index"\n'
            git("init", "-b", "main")
            (repo / "Cargo.lock").write_text(
                f'version = 4\n\n[[package]]\nname = "a"\nversion = "1.0.0"\n{src}',
                encoding="utf-8",
            )
            (repo / "tests/compat_corpus/v1_6_8").mkdir(parents=True)
            (repo / "tests/compat_corpus/v1_6_8/settings.json").write_text("{}\n", encoding="utf-8")
            git("add", ".")
            git("commit", "-m", "base")
            base_sha = git("rev-parse", "HEAD")

            (repo / "Cargo.lock").write_text(
                f'version = 4\n\n[[package]]\nname = "a"\nversion = "1.0.0"\n{src}\n[[package]]\nname = "b"\nversion = "1.0.0"\n{src}',
                encoding="utf-8",
            )
            (repo / "tests/compat_corpus/v1_6_8/settings.json").write_text('{"mutated": true}\n', encoding="utf-8")
            git("add", ".")
            git("commit", "-m", "head")
            head_sha = git("rev-parse", "HEAD")

            lock_probs = git_cargo_lock_problems(base_sha, head_sha, repo_root=repo)
            self.assertEqual(len(lock_probs), 1)
            self.assertEqual(
                git_cargo_lock_problems(base_sha, head_sha, labels=(DEPS_APPROVED_LABEL,), repo_root=repo),
                [],
            )
            corpus_probs = git_compat_corpus_problems(base_sha, head_sha, repo_root=repo)
            self.assertEqual(len(corpus_probs), 1)
            self.assertIn("immutable", corpus_probs[0])


if __name__ == "__main__":
    unittest.main()
