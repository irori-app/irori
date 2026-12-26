//! Exercise the same edit and reset path as the controls, across scopes.
//! This checks the settings store, not the host-side effect of a setting.
use gpui_kit::{AppContext as _, TestAppContext};
use irori_core::{GameId, Runner};
use irori_ui::backend;
use serde_json::Value;

use crate::form::{FormTarget, SettingsForm};
use crate::registry::FieldKind;

fn check_edits(target: FormTarget, cx: &mut TestAppContext) {
    let (window, form) = crate::ui_tests::open(cx, move |w, cx| SettingsForm::new(target, w, cx));
    cx.update_window(window, |_, w, cx| {
        form.update(cx, |form, cx| {
            let store = backend(cx);
            let read = |form: &SettingsForm| {
                match &form.target {
                    FormTarget::Game(id) => serde_json::to_value(store.settings.game(id)),
                    _ => serde_json::to_value(store.settings.app()),
                }
                .expect("serialized effective settings")
            };
            let mut errors = Vec::new();
            let mut checked = 0;
            for field in form.fields.clone() {
                let path = field.path;
                let before = form.value(path).cloned().unwrap_or_default();
                let changed = match field.kind {
                    FieldKind::Toggle => Value::Bool(!form.bool_value(path)),
                    FieldKind::Choice(options) => {
                        let Some(other) = options.iter().find(|o| !o.value.matches(&before)) else {
                            continue;
                        };
                        other.value.to_json()
                    }
                    _ => continue,
                };
                let defaults = store.settings.app().clone();
                form.write(path, changed.clone(), w, cx);
                let stored = read(form);
                let persisted = crate::value::get_path(&stored, path)
                    .cloned()
                    .unwrap_or_default();
                if persisted != changed || form.value(path) != Some(&changed) {
                    errors.push(format!("{path}: expected {changed}, got {persisted}"));
                }
                if let FormTarget::Game(id) = &form.target {
                    if !store
                        .settings
                        .overrides(id)
                        .is_overridden(field.override_key())
                    {
                        errors.push(format!("{path}: missing override"));
                    }
                    assert_eq!(
                        serde_json::to_value(store.settings.app()).unwrap(),
                        serde_json::to_value(&defaults).unwrap(),
                        "{path} changed defaults"
                    );
                }
                form.reset_field(path, w, cx);
                let restored = read(form);
                let actual = crate::value::get_path(&restored, path)
                    .cloned()
                    .unwrap_or_default();
                if actual != before || form.value(path).cloned().unwrap_or_default() != before {
                    errors.push(format!("{path}: reset to {actual}, expected {before}"));
                }
                if let FormTarget::Game(id) = &form.target
                    && store
                        .settings
                        .overrides(id)
                        .is_overridden(field.override_key())
                {
                    errors.push(format!("{path}: retained override"));
                }
                checked += 1;
                println!("roundtrip {:?} {path}", form.target);
            }
            let expected = form
                .fields
                .iter()
                .filter(|field| match field.kind {
                    FieldKind::Toggle => true,
                    FieldKind::Choice(options) => {
                        let before = form.value(field.path).cloned().unwrap_or_default();
                        options.iter().any(|o| !o.value.matches(&before))
                    }
                    _ => false,
                })
                .count();
            let min_expected = if cfg!(windows) && form.target == FormTarget::Defaults {
                10
            } else {
                11
            };
            assert_eq!(checked, expected);
            assert!(
                checked >= min_expected,
                "expected at least {min_expected} roundtrip controls for {:?}, got {checked}",
                form.target
            );
            assert!(errors.is_empty(), "{}", errors.join("\n"));
        });
    })
    .expect("settings window");
}

#[gpui_kit::test]
fn roundtrip_app_controls(cx: &mut TestAppContext) {
    check_edits(FormTarget::App, cx)
}

#[gpui_kit::test]
fn roundtrip_default_controls(cx: &mut TestAppContext) {
    check_edits(FormTarget::Defaults, cx)
}

#[gpui_kit::test]
fn roundtrip_game_controls(cx: &mut TestAppContext) {
    check_edits(
        FormTarget::Game(GameId::new(Runner::Sideload, "roundtrip")),
        cx,
    )
}
