//! Appearance must stay usable while the inventory or a trial changes.
use super::*;
use crate::theme::{
    gallery,
    store::{ThemeRef, UserTheme},
};
use irori_ui_bigpicture::{editor_draft::EditorPane, pack_runtime::InstalledPackSummary};

#[gpui_kit::test]
fn stale_slot_does_not_reveal_a_tab_or_steal_layout_focus(cx: &mut TestAppContext) {
    let (_guard, _power, handle, view) = open_at_size(cx, 1280., 800., vec![]);
    view.update(cx, |v, cx| {
        irori_ui::models(cx).settings.clone().update(cx, |s, cx| {
            Arc::make_mut(&mut s.app).ui.pack_slots.bigpicture_pack = Some("missing.pack".into());
            cx.notify();
        });
        v.open_editor(cx);
    });
    draw_window(cx, handle);
    cx.dispatch_action(handle, gamepad::NextTrigger);
    cx.read(|cx| {
        let v = view.read(cx);
        assert!(!v.community_available(cx));
        let ed = v.look.editor.as_ref().unwrap();
        assert_eq!(ed.pane, EditorPane::Settings);
        assert_eq!(ed.rows()[ed.ix], EditorRow::Layout);
    });
    assert!(
        VisualTestContext::from_window(handle, cx)
            .debug_bounds("bp-editor-pane-tabs")
            .is_none()
    );
}

#[gpui_kit::test]
fn losing_last_pack_or_trial_returns_input_to_layouts(cx: &mut TestAppContext) {
    let (_guard, _power, handle, view) = open_at_size(cx, 1280., 800., vec![]);
    view.update(cx, |v, cx| v.open_editor(cx));
    draw_window(cx, handle);
    for trial in [false, true] {
        view.update(cx, |v, cx| {
            v.packs.load_gen += 1;
            if trial {
                v.packs.bp_trial_bar = Some(cx.new(|_| StubAddonView).into());
            } else {
                v.packs.installed.push(InstalledPackSummary {
                    id: "community.pack".into(),
                    name: "Community".into(),
                    dir: Default::default(),
                });
            }
            assert!(v.community_available(cx));
            cx.notify();
        });
        cx.dispatch_action(handle, gamepad::NextTrigger);
        draw_window(cx, handle);
        assert!(
            VisualTestContext::from_window(handle, cx)
                .debug_bounds("bp-packs-pane")
                .is_some()
        );
        view.update(cx, |v, cx| {
            v.packs.installed.clear();
            v.packs.bp_trial_bar = None;
            cx.notify();
        });
        if trial {
            draw_window(cx, handle);
        }
        cx.dispatch_action(handle, gamepad::Confirm);
        cx.read(|cx| {
            let v = view.read(cx);
            let ed = v.look.editor.as_ref().unwrap();
            assert_eq!(ed.pane, EditorPane::Settings);
            assert_eq!(ed.packs_ix, 0);
            assert_eq!(v.overlay, Some(Overlay::Picker));
            assert!(v.packs.bp_packs_panel.is_none());
        });
        cx.dispatch_action(handle, gamepad::Back);
    }
}

#[gpui_kit::test]
fn imported_themes_are_separate_from_builtin_colors_and_keep_layout(cx: &mut TestAppContext) {
    let (_guard, _power, handle, view) = open_at_size(cx, 1280., 800., vec![]);
    view.update(cx, |v, cx| v.open_editor(cx));
    draw_window(cx, handle);
    let original = view.update(cx, |v, cx| {
        v.look.user.push(UserTheme {
            id: "blue-hour".into(),
            theme: gallery::all()[1].theme.clone(),
        });
        assert!(v.community_available(cx));
        assert_eq!(v.look.choices().len(), gallery::all().len());
        cx.notify();
        v.look.layout()
    });
    cx.dispatch_action(handle, gamepad::NextTrigger);
    draw_window(cx, handle);
    let imported = ThemeRef::User("blue-hour".into());
    cx.read(|cx| {
        let v = view.read(cx);
        assert_eq!(v.look.choices(), vec![imported.clone()]);
        let opts = v.editor_choice_options(EditorRow::Theme);
        assert_eq!(
            opts[0].badge,
            Some(irori_ui::i18n::t("bigpicture.editor.imported"))
        );
    });
    cx.dispatch_action(handle, gamepad::Confirm);
    draw_window(cx, handle);
    cx.read(|cx| assert_eq!(view.read(cx).overlay, Some(Overlay::Picker)));
    cx.dispatch_action(handle, gamepad::Confirm);
    cx.dispatch_action(handle, gamepad::PrevTrigger);
    cx.read(|cx| {
        let v = view.read(cx);
        let ed = v.look.editor.as_ref().unwrap();
        assert_eq!(ed.source, imported);
        assert_eq!(ed.pane, EditorPane::Settings);
        assert_eq!(v.look.layout(), original);
        assert!(
            v.look
                .choices()
                .iter()
                .all(|t| matches!(t, ThemeRef::BuiltIn(_)))
        );
    });
}
