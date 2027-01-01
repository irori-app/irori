"""Offline maintenance examples: the Studio is absent from these fixtures."""

from unittest import TestCase

import check_theme_surfaces as check


def source(kind):
    return f"""
pub enum {kind} {{
    Game,
    Delete,
}}

irori_ui::theme_destinations! {{
    {kind} {{
        Self::Game => "example.game": Editable(Game);
        Self::Delete => "example.delete": Protected(Destructive);
    }}
}}

fn init(cx: &mut App) {{
    irori_ui::theme_registry::register::<{kind}>(cx);
}}
"""


def add_screen(text, policy=None):
    text = text.replace("    Game,", "    Game,\n    Calendar,")
    if policy:
        text = text.replace("        Self::Game", f'        Self::Calendar => "example.calendar": {policy};\n        Self::Game')
    return text


class Coverage(TestCase):
    def check(self, text, kind="Route"):
        host = 'fn draw(cx: &App) { render(scene::desktop("example.game", cx)); }'
        if '"example.calendar": Editable(' in text:
            host += '\nfn calendar(cx: &App) { render(scene::desktop("example.calendar", cx)); }'
        return check.inspect({"owner.rs": text, "view.rs": host}, {kind})

    def test_shared_pack_ids_are_not_desktop_controls(self):
        rows, errors = self.check(source("Route"))
        self.assertEqual(errors, [])
        self.assertTrue(check.PORTABLE.keys().isdisjoint(rows))
        for key, template in check.PORTABLE.items():
            self.assertIn(f'("{key}", Template::{template})', check.index(rows))
            self.assertNotIn(f"| `{key}` |", check.reference(rows))

    def test_both_navigation_levels_require_a_policy(self):
        for kind in ("Route", "SettingsSection", "DrawerPane", "Overlay"):
            with self.subTest(kind=kind):
                text = source(kind)
                _, errors = self.check(add_screen(text), kind)
                self.assertIn(f"{kind}::Calendar", " ".join(errors))
                for policy in ("Inherit", "Editable(Library)", "Protected(Confirmation)"):
                    rows, errors = self.check(add_screen(text, policy), kind)
                    self.assertEqual(errors, [])
                    self.assertEqual(rows["example.calendar"][1], policy)

    def test_cannot_hide_missing_cases_or_reuse_a_key(self):
        for bad in (
            source("Route").replace("Self::Delete", "_"),
            source("Route").replace("example.delete", "example.game"),
            source("Route").replace("Protected(Destructive)", "Protected"),
            source("Route").replace("register::<", "forgot_to_register::<"),
        ):
            self.assertTrue(self.check(bad)[1])

    def test_capability_loss_even_with_regenerated_markdown(self):
        rows, errors = self.check(source("Route"))
        self.assertEqual(errors, [])
        previous = check.reference(rows)
        self.assertFalse(check.compatibility(rows, previous))
        for before, after in [("example.game", "example.renamed"),
                              ("Editable(Game)", "Inherit"),
                              ("Editable(Game)", "Editable(Menu)"),
                              ("Protected(Destructive)", "Editable(Game)")]:
            changed, _ = self.check(source("Route").replace(before, after))
            self.assertTrue(check.compatibility(changed, previous))

    def test_raw_windows_modals_and_aliases_cannot_bypass_registration(self):
        for raw in ["window.open_dialog(cx, f)", "window.open_sheet_at(pos, cx, f)",
                    "w . open_alert_dialog(cx, f)", "cx.open_window(options, f)",
                    "gpui_kit::open_window(o, cx, f)", "use gpui_kit::{open_window as popup};",
                    "use gpui_kit::open_window as popup;", "WindowExt::open_dialog(w, cx, f)"]:
            self.assertTrue(check.boundaries("owner.rs", f"fn f() {{ {raw} }}"), raw)
        for allowed in ["// window.open_dialog(cx, f)", "irori_ui::native::dialog(w, cx, f)",
                        "#[cfg(test)] mod tests { fn open() { cx.open_window(o,f); } }"]:
            self.assertFalse(check.boundaries("owner.rs", allowed))

    def test_editable_requires_a_production_consumer_and_protection_blocks_one(self):
        for kind in ("Route", "SettingsSection"):
            with self.subTest(kind=kind):
                owner = add_screen(source(kind), "Editable(Library)")
                game = 'fn render(cx: &App) { render(scene::desktop("example.game", cx)); }'
                use = 'scene::desktop("example.calendar", cx)'
                files = {"owner.rs": owner, "view.rs": game}
                for fake in ("", "// " + use, "#[cfg(test)] fn draw() { " + use + "; }",
                             'fn label() { let _ = r#"' + use + '"#; }'):
                    files["calendar.rs"] = fake
                    self.assertIn("example.calendar", " ".join(check.inspect(files, {kind})[1]))
                files["calendar.rs"] = "fn render(cx: &App) { draw(" + use + "); }"
                self.assertEqual(check.inspect(files, {kind})[1], [])
                files["owner.rs"] = owner.replace("Editable(Library)", "Protected(Session)")
                self.assertIn("example.calendar", " ".join(check.inspect(files, {kind})[1]))
                files["owner.rs"] = owner.replace("Editable(Library)", "Inherit")
                del files["calendar.rs"]
                self.assertEqual(check.inspect(files, {kind})[1], [])

    def test_only_an_editable_destination_reuses_the_template_in_the_generated_index(self):
        for policy in ("Inherit", "Editable(Library)", "Protected(Destructive)"):
            with self.subTest(policy=policy):
                rows, errors = self.check(add_screen(source("Route"), policy))
                self.assertEqual(errors, [])
                self.assertEqual(rows["example.calendar"][1], policy)
                self.assertIn("example.calendar", check.reference(rows))
                self.assertEqual(
                    '("example.calendar", Template::Library)' in check.index(rows),
                    policy == "Editable(Library)",
                )
                self.assertNotIn("example.delete", check.index(rows))

    def test_comment_or_fixture_cannot_install_a_route_or_supply_a_policy(self):
        for kind in ("Route", "SettingsSection"):
            text = source(kind)
            head, body = text.split("irori_ui::theme_destinations!")
            decl, init = body.split("fn init")
            decl = "irori_ui::theme_destinations!" + decl
            init = "fn init" + init
            for wrap in ("/* {} */", '#[cfg(test)] mod mock {{ {} }}',
                         'const EXAMPLE: &str = r#"{}"#;'):
                with self.subTest(kind=kind, wrap=wrap):
                    self.assertTrue(self.check(head + wrap.format(decl) + init, kind)[1])
                    self.assertTrue(self.check(head + decl + wrap.format(init), kind)[1])
            for test in ("#[test]", "#[gpui_kit::test]", "#[tokio::test]",
                         "#[cfg(all(test, windows))]", "#[cfg(not(not(test)))]"):
                self.assertTrue(self.check(head + decl + test + init, kind)[1], test)
            for prod in ('#[cfg(any(target_os = "linux", windows, test))]',
                         '#[cfg(not(test))]', '#[cfg(all(unix, any(test, feature="ui")))]'):
                self.assertEqual(self.check(head + decl + prod + init, kind)[1], [], prod)

    def test_compact_inner_enum_and_new_case_without_trailing_comma(self):
        owner = source("SettingsSection").replace(
            "    Game,\n    Delete,", " Game, Delete, #[cfg(windows)] Extra { data: Vec<(A, B)> }"
        )
        self.assertIn("SettingsSection::Extra", " ".join(self.check(owner, "SettingsSection")[1]))

    def test_discarded_result_is_not_a_native_binding(self):
        for kind in ("Route", "SettingsSection"):
            owner = source(kind)
            call = 'scene::desktop("example.game", cx)'
            for discarded in (call + ";", "let _ = " + call + ";", "drop(" + call + ");"):
                _, errors = check.inspect({"owner.rs": owner, "view.rs": "fn draw(){\n" + discarded + "}"}, {kind})
                self.assertIn("view.rs:2: example.game discards", " ".join(errors))
            for good in (call, "draw(" + call + ");", "let p = " + call + "; render(p);"):
                _, errors = check.inspect({"owner.rs": owner, "view.rs": "fn draw(){" + good + "}"}, {kind})
                self.assertEqual(errors, [], good)

    def test_window_boundary_includes_receiver_and_qualified_calls(self):
        for code in ("self.open_window(options, f)", "this.open_window(options, f)",
                     "AppContext::open_window(cx,o,f)", "gpui::open_window(cx,o,f)",
                     "use gpui::{AppContext, open_window as create};"):
            self.assertTrue(check.boundaries("view.rs", code), code)


class FieldReference(TestCase):
    def test_recursive_scene_fields_are_documented_exactly_once(self):
        node = {"$ref": "#/$defs/node"}
        schema = {
            "properties": {"scenes": {"additionalProperties": node}},
            "$defs": {"node": {"properties": {
                "children": {"items": node}, "style": {"properties": {"gap": {}}},
            }}},
        }
        guide = """### Field contract
| scenes | map | empty | load once |
| node.children, node.style | objects | empty | layout |
| style.gap | rem | 0.75 | layout |
"""
        self.assertEqual(check.field_errors(schema, guide), [])
        for field, broken in (
            ("style.gap", guide.replace("style.gap", "style.old")),
            ("style.old", guide.replace("style.gap", "style.old")),
            ("style.gap", guide.replace("style.gap", "style.gap, style.gap")),
            ("style.gap", guide.replace("0.75", "")),
        ):
            self.assertTrue(any(field in e for e in check.field_errors(schema, broken)))
        schema["$defs"]["node"]["properties"]["opacity"] = {}
        self.assertIn("node.opacity", check.field_errors(schema, guide)[0])

    def test_inline_track_fields_use_the_same_keyframe_contract(self):
        schema = {
            "properties": {"scenes": {"$ref": "#/$defs/lane"}},
            "$defs": {
                "lane": {"properties": {"keys": {"$ref": "#/$defs/rule/properties/keyframes"}}},
                "rule": {"properties": {"keyframes": {"items": {"properties": {"at": {}, "value": {}}}}}},
            },
        }
        self.assertEqual(check.scene_fields(schema), {"scenes", "lane.keys", "keyframes.at", "keyframes.value"})

    def test_conditional_then_else_branches_are_collected(self):
        schema = {
            "properties": {
                "scenes": {
                    "properties": {
                        "composition": {
                            "if": {"properties": {"version": {"const": 2}}},
                            "then": {"$ref": "#/$defs/v2"},
                            "else": {"properties": {"version": {"const": 1}, "legacy": {}}},
                        }
                    }
                }
            },
            "$defs": {
                "v2": {"properties": {"version": {"const": 2}, "drawer": {}}},
            },
        }
        self.assertEqual(
            check.scene_fields(schema),
            {"scenes", "scenes.composition", "composition.version", "composition.legacy", "v2.version", "v2.drawer"},
        )
