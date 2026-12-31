"""Offline tests for the template, UI gate and review lifecycle."""

from contextlib import redirect_stdout
import io
import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import pr_rules as rules


TEMPLATE = (Path(__file__).resolve().parents[1] / "PULL_REQUEST_TEMPLATE.md").read_text()
UI = ["crates/feature-library/src/view.rs"]
CHECKED = TEMPLATE.replace("- [ ] ", "- [x] ").replace("Tests run:", "Tests run: menu tests passed")
BEFORE = "![Before](https://example.org/base.png)"
AFTER = '<img src="https://example.org/new.png">'
VISUAL = CHECKED.replace("### Before", "### Before\n" + BEFORE) + AFTER
WAIVER = CHECKED.replace("Why unchanged:", "Why unchanged: moved tests only")
LABEL = [rules.NO_VISUAL_CHANGE_LABEL]


class ReviewTests(unittest.TestCase):
    def test_template_requires_completed_ui_only_for_ui_changes(self):
        for path in ("crates/ui-kit/src/components/button.rs", "crates/ui-desktop/src/glass.rs",
                     "crates/ui-dialogs/src/lib.rs", "crates/ui-bigpicture/src/lib.rs",
                     "crates/prefix-ui/src/lib.rs", "assets/themes/irori.json", "assets/brand/logo.svg"):
            self.assertTrue(rules.check_ui_screenshots([path], TEMPLATE), path)
        self.assertFalse(rules.check_ui_screenshots(["docs/guide.md"], TEMPLATE))
        self.assertFalse(rules.check_ui_screenshots(["crates/ui/locales/en.json"], None))
        self.assertTrue(rules.check_ui_screenshots(UI, None))
        self.assertFalse(rules.check_ui_screenshots(UI, VISUAL))
        for item in rules.UI_CHECKS:
            self.assertTrue(rules.check_ui_screenshots(UI, VISUAL.replace(item, "")), item)

    def test_captures_are_distinct_visible_and_in_the_right_sections(self):
        attachment = "https://github.com/user-attachments/assets/abc-123"
        self.assertFalse(rules.check_ui_screenshots(UI, VISUAL.replace(AFTER, attachment)))
        for invalid in ("", BEFORE, BEFORE.replace(".png", ".png?size=1"),
                        "<!-- " + AFTER + " -->", "```\n" + AFTER + "\n```",
                        "~~~\n" + AFTER + "\n~~~", "`" + AFTER + "`", "    " + AFTER,
                        "> " + AFTER, "## Elsewhere\n" + AFTER):
            with self.subTest(invalid=invalid):
                self.assertTrue(rules.check_ui_screenshots(UI, VISUAL.replace(AFTER, invalid)))
        self.assertTrue(rules.check_ui_screenshots(UI, VISUAL.replace(BEFORE, "")))

    def test_exception_waives_only_captures(self):
        self.assertFalse(rules.check_ui_screenshots(UI, WAIVER, labels=LABEL, approved=True))
        self.assertTrue(rules.check_ui_screenshots(UI, WAIVER, labels=LABEL))
        self.assertTrue(rules.check_ui_screenshots(UI, WAIVER, approved=True))
        for body in (CHECKED, WAIVER.replace("menu tests passed", "not run"),
                     WAIVER.replace("[x]", "[ ]"), WAIVER.replace("moved tests only", "TBD")):
            self.assertTrue(rules.check_ui_screenshots(UI, body, labels=LABEL, approved=True))

    def test_approval_is_scoped_to_other_maintainers_and_current_revision(self):
        def approved(*reviews):
            return rules.current_approval(reviews, "* @Reviewer @author\n/docs/ @guest", "Author", "new")
        valid = {"user": {"login": "reviewer"}, "commit_id": "new", "state": "APPROVED"}
        self.assertTrue(approved(valid, dict(valid, state="COMMENTED")))
        for user in (None, {"login": "author"}, {"login": "guest"}):
            self.assertFalse(approved(dict(valid, user=user)))
        self.assertFalse(approved(dict(valid, commit_id="old")))
        for state in ("DISMISSED", "CHANGES_REQUESTED"):
            revoked = dict(valid, state=state)
            self.assertFalse(approved(valid, revoked))
            self.assertTrue(approved(revoked, valid))

    def test_reads_paginated_reviews_and_base_owners(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "reviews.json"
            path.write_text(json.dumps([[], [{"user": {"login": "dev"}, "state": "APPROVED",
                                               "commit_id": "head"}]]))
            with patch.dict(os.environ, PR_REVIEWS_FILE=str(path), PR_AUTHOR="other"), \
                    patch("subprocess.check_output", return_value="* @dev") as read:
                self.assertTrue(rules._waiver_approved("base", "head"))
                read.assert_called_once_with(["git", "show", "base:.github/CODEOWNERS"], text=True)

    def test_cli_draft_warns_ready_fails_and_complete_passes(self):
        args = ["--title", "feat: change panel", "--head", "feat/panel", "--base", "main",
                "--rs-added", "2", "--base-sha", "base", "--head-sha", "head"]
        with patch.dict(os.environ, {}, clear=True), patch.object(rules, "git_changed_files", return_value=UI), \
                patch.object(rules, "git_large_rs_warnings", return_value=[]), \
                patch.object(rules, "git_i18n_parity_problems", return_value=[]), redirect_stdout(io.StringIO()):
            body = ("## Plain-language summary\n\nPlayers can change the panel without losing their "
                    "previously saved choices.\n\n## Technical details\n\n"
                    "Preserve the selected item when reopening the menu.\n")
            self.assertEqual(rules.main(args + ["--body", body, "--draft"]), 0)
            self.assertEqual(rules.main(args + ["--body", body]), 1)
            visual = body + "\n## UI review" + VISUAL.split("## UI review")[1]
            self.assertEqual(rules.main(args + ["--body", visual]), 0)

    def test_workflow_checks_out_pr_merge_ref_on_review_events(self):
        workflow = (Path(__file__).resolve().parents[1] / "workflows" / "pr-rules.yml").read_text(encoding="utf-8")
        self.assertIn("pull_request_review:", workflow)
        self.assertIn(
            "ref: ${{ github.event_name == 'pull_request_review' && format('refs/pull/{0}/merge', github.event.pull_request.number) || '' }}",
            workflow,
        )
