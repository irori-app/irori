use super::*;
use crate::style::{TEXT_CONTRAST, contrast};
use irori_core::settings::{ThemePreference, UiPrefs};

#[gpui_kit::test]
fn sources_and_messages_remain_legible_on_tinted_rows(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::install(cx);
        for theme in [ThemePreference::Light, ThemePreference::Dark] {
            crate::theme::apply(
                &UiPrefs {
                    theme,
                    ..Default::default()
                },
                None,
                cx,
            );
            let t = cx.theme();
            for row in [
                t.danger.opacity(0.16),
                t.warning.opacity(0.06),
                t.list_active,
                t.list_hover,
            ] {
                for tone in [t.warning, t.danger, t.info, t.primary, t.muted_foreground] {
                    for overlay in [
                        None,
                        Some(tone.opacity(0.12)),
                        Some(t.warning.opacity(0.32)),
                    ] {
                        let ink = row_ink(tone, Some(row), overlay, cx);
                        for base in [t.background, t.secondary] {
                            let bg = base.blend(row);
                            let ratio = contrast(ink, overlay.map_or(bg, |tint| bg.blend(tint)));
                            assert!(ratio >= TEXT_CONTRAST, "{theme:?} {tone:?}: {ratio:.2}");
                        }
                    }
                }
            }
        }
    });
}
