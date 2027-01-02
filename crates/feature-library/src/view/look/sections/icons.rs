//! Compact artwork controls.
use super::*;
pub(super) fn thumbnail(
    tab_state: &TabLookState,
    view: &WeakEntity<LibraryView>,
    cx: &App,
) -> AnyElement {
    labeled_bar(
        Some("look-thumbnail"),
        control_label(t("library.look.thumbnail"), cx),
        [
            (
                false,
                "look-thumb-default",
                t("library.look.thumbnail_default"),
            ),
            (true, "look-thumb-icon", t("library.edit.slot.icon")),
        ]
        .into_iter()
        .map(|(value, id, label)| {
            let view = view.clone();
            Segment::new(id, label, tab_state.icons.list_icons == value, move |cx| {
                view.update(cx, |v, cx| v.set_list_icons(value, cx)).ok();
            })
        }),
        cx,
    )
}
pub(in super::super) fn icon_controls(
    style: irori_settings_schema::IconStyle,
    focus: bool,
    view: &WeakEntity<LibraryView>,
    cx: &App,
) -> [AnyElement; 2] {
    use irori_settings_schema::{FocusCoverSize as Size, IconStyle};
    let toggle = view.clone();
    let sizes = labeled_bar(
        Some("look-icon-size"),
        control_label(t("library.look.icon_size"), cx),
        [
            (Size::Small, "look-icon-small", t("library.look.icon_small")),
            (
                Size::Medium,
                "look-icon-medium",
                t("library.look.icon_medium"),
            ),
            (Size::Large, "look-icon-large", t("library.look.icon_large")),
        ]
        .into_iter()
        .map(|(size, id, label)| {
            let view = view.clone();
            Segment::new(id, label, style.size == size, move |cx| {
                view.update(cx, |v, cx| {
                    v.set_icon_style(focus, IconStyle { size, ..style }, cx)
                })
                .ok();
            })
        }),
        cx,
    );
    [
        sizes,
        switch_row(
            "look-icon-titles",
            IconName::Tag,
            UiColors::of(cx).primary,
            t("library.look.icon_titles"),
            !style.hide_titles,
            move |visible, cx| {
                toggle
                    .update(cx, |v, cx| {
                        v.set_icon_style(
                            focus,
                            IconStyle {
                                hide_titles: !visible,
                                ..style
                            },
                            cx,
                        )
                    })
                    .ok();
            },
            cx,
        ),
    ]
}
