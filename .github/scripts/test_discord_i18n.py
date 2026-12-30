"""Tests for discord_i18n.py: python3 -m unittest discover -s .github/scripts"""

from __future__ import annotations

import json
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import discord_i18n
import pr_rules


class DiscordI18nTests(unittest.TestCase):
    def test_all_translatable_locales_produce_valid_pr_metadata(self):
        self.assertNotIn("en", discord_i18n.TRANSLATABLE_LOCALES)
        self.assertEqual(len(discord_i18n.TRANSLATABLE_LOCALES), 18)

        for code in discord_i18n.TRANSLATABLE_LOCALES:
            with self.subTest(locale=code):
                slug = discord_i18n.locale_to_slug(code)
                self.assertEqual(discord_i18n.slug_to_locale(slug), code)
                branch = discord_i18n.community_branch(code)
                title = discord_i18n.community_pr_title(code)
                body = discord_i18n.render_pr_body(
                    code,
                    [
                        {
                            "crate": "ui",
                            "key": "ui.actions.add",
                            "previous": "Old",
                            "updated": "New",
                            "author": "alice",
                            "author_id": "12345",
                            "reviewer": "edward",
                            "suggestion_id": "sug_1",
                        }
                    ],
                )
                problems = pr_rules.check(
                    title=title,
                    head=branch,
                    base=pr_rules.MAIN,
                    body=body,
                )
                self.assertEqual(problems, [])

    def test_rejects_english_locale(self):
        with self.assertRaises(ValueError):
            discord_i18n.locale_to_slug("en")

    def test_derive_context_produces_clean_breadcrumbs(self):
        self.assertEqual(
            discord_i18n.derive_context(
                "feature-settings",
                "settings.storage.cleanup.download_leftovers.confirm_description",
            ),
            "Storage › Cleanup › Download Leftovers",
        )
        self.assertEqual(discord_i18n.derive_context("ui", "ui.backups.cancel"), "Backups")
        self.assertEqual(discord_i18n.derive_context("ui", "ui.close"), "")

    def test_normalize_validates_placeholders_and_line_endings(self):
        self.assertEqual(
            discord_i18n.normalize_translation_value("  Executando {name}\r\n  ", "Running {name}"),
            "Executando {name}",
        )
        with self.assertRaisesRegex(ValueError, "missing \\{name\\}"):
            discord_i18n.normalize_translation_value("Executando {nome}", "Running {name}")
        with self.assertRaisesRegex(ValueError, "empty"):
            discord_i18n.normalize_translation_value("   ", "Save")
        with self.assertRaisesRegex(ValueError, "control characters"):
            discord_i18n.normalize_translation_value("Bad\x00value", "Good value")

    def test_apply_translation_preserves_key_order_utf8_and_lf(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            loc_dir = root / "crates" / "ui" / "locales"
            loc_dir.mkdir(parents=True)
            en_data = {
                "ui.z_first": "First {name}",
                "ui.a_second": "Second",
                "ui.m_third": "Third",
            }
            pt_data = {
                "ui.z_first": "Primeiro {name}",
                "ui.a_second": "Segundo",
                "ui.m_third": "Terceiro",
            }
            (loc_dir / "en.json").write_text(
                json.dumps(en_data, indent=2, ensure_ascii=False) + "\n",
                encoding="utf-8",
                newline="\n",
            )
            (loc_dir / "pt_BR.json").write_text(
                json.dumps(pt_data, indent=2, ensure_ascii=False) + "\n",
                encoding="utf-8",
                newline="\n",
            )

            res = discord_i18n.apply_translation(
                repo_root=root,
                locale="pt_BR",
                crate="ui",
                key="ui.z_first",
                value="Primeiro item: {name} — ação",
            )
            self.assertTrue(res["changed"])
            self.assertEqual(res["previous"], "Primeiro {name}")

            raw = (loc_dir / "pt_BR.json").read_bytes()
            self.assertNotIn(b"\r\n", raw)
            self.assertTrue(raw.endswith(b"\n"))

            loaded = json.loads(raw.decode("utf-8"))
            self.assertEqual(list(loaded.keys()), ["ui.z_first", "ui.a_second", "ui.m_third"])
            self.assertEqual(loaded["ui.z_first"], "Primeiro item: {name} — ação")

            # Applying identical value is idempotent.
            res2 = discord_i18n.apply_translation(
                repo_root=root,
                locale="pt_BR",
                crate="ui",
                key="ui.z_first",
                value="Primeiro item: {name} — ação",
            )
            self.assertFalse(res2["changed"])

    def test_apply_translation_inserts_missing_locale_key_in_en_order(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            loc_dir = root / "crates" / "feature-library" / "locales"
            loc_dir.mkdir(parents=True)
            en_data = {
                "library.a": "Alpha",
                "library.menu.select_multiple": "Select multiple",
                "library.z": "Omega",
            }
            pt_data = {
                "library.a": "Alfa",
                "library.z": "Ômega",
            }
            (loc_dir / "en.json").write_text(
                json.dumps(en_data, indent=2, ensure_ascii=False) + "\n",
                encoding="utf-8",
                newline="\n",
            )
            (loc_dir / "pt_BR.json").write_text(
                json.dumps(pt_data, indent=2, ensure_ascii=False) + "\n",
                encoding="utf-8",
                newline="\n",
            )

            res = discord_i18n.apply_translation(
                repo_root=root,
                locale="pt_BR",
                crate="feature-library",
                key="library.menu.select_multiple",
                value="Selecionar vários",
            )
            self.assertTrue(res["changed"])
            self.assertEqual(res["previous"], "Select multiple")

            loaded = json.loads((loc_dir / "pt_BR.json").read_text(encoding="utf-8"))
            self.assertEqual(
                list(loaded.keys()),
                ["library.a", "library.menu.select_multiple", "library.z"],
            )
            self.assertEqual(loaded["library.menu.select_multiple"], "Selecionar vários")
            self.assertEqual(
                pr_rules._check_single_locale_against_en(
                    "crates/feature-library/locales",
                    "pt_BR",
                    en_data,
                    loaded,
                    pt_data,
                ),
                [],
            )

    def test_merge_pr_entry_deduplicates_same_key_and_preserves_original_previous(self):
        first = discord_i18n.merge_pr_entry(
            [],
            {
                "crate": "ui",
                "key": "ui.actions.add",
                "previous": "Original",
                "updated": "Primeira revisão",
                "author": "alice",
                "author_id": "1",
                "reviewer": "mod1",
                "suggestion_id": "s1",
            },
        )
        second = discord_i18n.merge_pr_entry(
            first,
            {
                "crate": "ui",
                "key": "ui.actions.add",
                "previous": "Primeira revisão",
                "updated": "Segunda revisão",
                "author": "bob",
                "author_id": "2",
                "reviewer": "mod2",
                "suggestion_id": "s2",
            },
        )
        self.assertEqual(len(second), 1)
        self.assertEqual(second[0]["previous"], "Original")
        self.assertEqual(second[0]["updated"], "Segunda revisão")
        self.assertEqual(second[0]["author"], "bob")

    def test_pr_body_roundtrip_and_markdown_sanitization(self):
        entries = [
            {
                "crate": "ui",
                "key": "ui.actions.add",
                "previous": "A | B `code`\nline2",
                "updated": "C | D --> safe",
                "author": "@evil|ping",
                "author_id": "999",
                "reviewer": "edward",
                "suggestion_id": "s1",
            }
        ]
        body = discord_i18n.render_pr_body("pt_BR", entries)
        self.assertIn("`@evilping`", body)
        self.assertIn("A \\| B 'code' line2", body)
        self.assertIn("C \\| D --> safe", body)

        parsed = discord_i18n.parse_pr_entries(body)
        self.assertEqual(len(parsed), 1)
        self.assertEqual(parsed[0]["updated"], "C | D --> safe")

        summary = discord_i18n.extract_merge_summary("i18n/community-pt-br", body)
        self.assertEqual(summary["locale"], "pt_BR")
        self.assertEqual(summary["count"], 1)
        self.assertEqual(summary["contributors"], [{"id": "999", "name": "evilping"}])

    def test_build_locale_catalog_marks_duplicates_and_deterministic_ids(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for crate in ("feature-bigpicture", "feature-game", "feature-hud", "irori", "ui"):
                loc_dir = root / "crates" / crate / "locales"
                loc_dir.mkdir(parents=True)
                en_data = {"shared.cancel": "Cancel"} if crate in ("ui", "irori") else {}
                pt_data = {"shared.cancel": "Cancelar"} if crate in ("ui", "irori") else {}
                if crate == "ui":
                    en_data["ui.unique.save"] = "Save game"
                    pt_data["ui.unique.save"] = "Salvar jogo"
                if crate == "feature-hud":
                    en_data["settings.hud.title"] = "HUD"
                    pt_data["settings.hud.title"] = "HUD"
                (loc_dir / "en.json").write_text(json.dumps(en_data) + "\n", encoding="utf-8")
                (loc_dir / "pt_BR.json").write_text(json.dumps(pt_data) + "\n", encoding="utf-8")

            bundle = discord_i18n.build_locale_catalog(root, "pt_BR", sha="abc123")
            self.assertEqual(bundle["locale"], "pt_BR")
            self.assertEqual(bundle["count"], 4)
            by_key = {(e["c"], e["k"]): e for e in bundle["entries"]}
            self.assertTrue(by_key[("ui", "shared.cancel")].get("dup"))
            self.assertTrue(by_key[("irori", "shared.cancel")].get("dup"))
            self.assertNotIn("dup", by_key[("ui", "ui.unique.save")])
            self.assertEqual(by_key[("feature-hud", "settings.hud.title")]["ctx"], "Hud")
            self.assertEqual(
                by_key[("ui", "ui.unique.save")]["id"],
                discord_i18n.make_entry_id("ui", "ui.unique.save"),
            )

    def test_detect_changed_locales(self):
        self.assertEqual(
            discord_i18n.detect_changed_locales(["crates/ui/locales/pt_BR.json", "README.md"]),
            ["pt_BR"],
        )
        self.assertEqual(
            discord_i18n.detect_changed_locales(["crates/feature-hud/locales/ja.json"]),
            ["ja"],
        )
        self.assertEqual(
            discord_i18n.detect_changed_locales(["crates/ui/locales/en.json"]),
            list(discord_i18n.TRANSLATABLE_LOCALES),
        )

    def test_upsert_community_pr_creates_and_updates_draft_pr(self):
        entry = {
            "crate": "ui",
            "key": "ui.actions.add",
            "previous": "Old",
            "updated": "New",
            "author": "alice",
            "author_id": "10",
            "reviewer": "edward",
            "suggestion_id": "s1",
        }
        with mock.patch.object(pr_rules, "_github_api_request") as api_mock:
            api_mock.side_effect = [
                (200, [], None),
                (201, {"number": 42, "html_url": "https://github.com/irori-app/irori/pull/42"}, None),
            ]
            created = discord_i18n.upsert_community_pr(
                repo="irori-app/irori",
                locale="pt_BR",
                entry=entry,
                token="tok",
            )
            self.assertEqual(created["action"], "created")
            self.assertEqual(created["pr_number"], 42)
            post_call = api_mock.call_args_list[1]
            self.assertTrue(post_call.kwargs["payload"]["draft"])
            self.assertEqual(post_call.kwargs["payload"]["head"], "i18n/community-pt-br")

    def test_compute_hmac_signature_is_deterministic(self):
        sig1 = discord_i18n.compute_hmac_signature("secret", "1700000000", b'{"ok":true}')
        sig2 = discord_i18n.compute_hmac_signature("secret", "1700000000", b'{"ok":true}')
        self.assertTrue(sig1.startswith("sha256="))
        self.assertEqual(sig1, sig2)
        self.assertNotEqual(
            sig1,
            discord_i18n.compute_hmac_signature("other", "1700000000", b'{"ok":true}'),
        )

    def test_apply_translation_batch_applies_valid_items_and_isolates_failures(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            loc_dir = root / "crates" / "feature-game" / "locales"
            loc_dir.mkdir(parents=True)
            en_data = {
                "game.menu.shortcuts": "Shortcuts",
                "game.menu.rerun_setup": "Re-run first-launch setup",
            }
            pt_data = {}
            (loc_dir / "en.json").write_text(json.dumps(en_data, indent=2) + "\n", encoding="utf-8")
            (loc_dir / "pt_BR.json").write_text(json.dumps(pt_data, indent=2) + "\n", encoding="utf-8")

            batch = discord_i18n.apply_translation_batch(
                repo_root=root,
                locale="pt_BR",
                items=[
                    {
                        "suggestion_id": "s1",
                        "crate": "feature-game",
                        "key": "game.menu.shortcuts",
                        "value": "Atalhos",
                        "author": "w2eye",
                        "author_id": "1",
                        "reviewer": "edward",
                    },
                    {
                        "suggestion_id": "s2",
                        "crate": "feature-game",
                        "key": "game.does.not.exist",
                        "value": "Inválido",
                        "author": "w2eye",
                        "author_id": "1",
                        "reviewer": "edward",
                    },
                    {
                        "suggestion_id": "s3",
                        "crate": "feature-game",
                        "key": "game.menu.rerun_setup",
                        "value": "Refazer configuração inicial",
                        "author": "w2eye",
                        "author_id": "1",
                        "reviewer": "edward",
                    },
                ],
            )
            self.assertTrue(batch["changed"])
            self.assertEqual(batch["applied_count"], 2)
            self.assertEqual(batch["changed_files"], ["crates/feature-game/locales/pt_BR.json"])
            statuses = {r["suggestion_id"]: r["status"] for r in batch["results"]}
            self.assertEqual(statuses, {"s1": "applied", "s2": "failed", "s3": "applied"})

            saved = json.loads((loc_dir / "pt_BR.json").read_text(encoding="utf-8"))
            self.assertEqual(saved["game.menu.shortcuts"], "Atalhos")
            self.assertEqual(saved["game.menu.rerun_setup"], "Refazer configuração inicial")


if __name__ == "__main__":
    unittest.main()
