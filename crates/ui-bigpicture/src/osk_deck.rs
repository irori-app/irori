//! Reusable docked 10-foot on-screen virtual keyboard (OSK) deck shared by
//! Home, Library, Log filter, File Picker, Mod Store, and Media & Activity.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px, rems,
};
use irori_ui::gamepad::{ControllerKind, GamepadInput};
use irori_ui::i18n::{t, t_args};
use irori_ui::motion::rise_in;

use crate::colors::Colors;
use crate::glyphs::active_kind;
use crate::layout::Metrics;
use crate::osk::{OskKey, OskLayer, OskLayout, OskState};
use crate::row_helpers::{bp_h_box, bp_tag, bp_v_box};

/// Callback invoked when a user clicks a key on the docked OSK deck.
pub type OskKeyClick = Rc<dyn Fn(usize, usize, OskKey, &mut Window, &mut App)>;

/// Height reserved at the bottom of Home layouts while the OSK is open so the
/// active shelf/collection stays visible directly above the floating keyboard deck.
pub fn dock_height(m: Metrics) -> f32 {
    if m.compact { 15.8 } else { 18.4 }
}

pub fn format_match_count(count: usize) -> SharedString {
    if count == 1 {
        t("bigpicture.search.matches_one")
    } else {
        t_args(
            "bigpicture.search.matches_other",
            &[("count", count.to_string().as_str())],
        )
    }
}

pub fn osk_key_spec(
    key: OskKey,
    layout: OskLayout,
    layer: OskLayer,
    matches: Option<usize>,
    kind: Option<ControllerKind>,
    compact: bool,
) -> (
    SharedString,
    Option<IconName>,
    Option<&'static str>,
    Option<f32>,
) {
    let g = |inp| kind.map(|k| k.glyph(inp));
    let w = |cw, fw| Some(if compact { cw } else { fw });
    match key {
        OskKey::Char(".") => (SharedString::new_static("."), None, None, w(3.4, 4.0)),
        OskKey::Char(ch) => {
            let s = if layer == OskLayer::Alpha {
                SharedString::from(ch.to_lowercase())
            } else {
                SharedString::new_static(ch)
            };
            (s, None, None, None)
        }
        OskKey::Shift => (
            t("bigpicture.osk.shift"),
            Some(IconName::ArrowUp),
            None,
            w(5.4, 6.8),
        ),
        OskKey::Backspace => (
            SharedString::default(),
            Some(IconName::ArrowLeft),
            g(GamepadInput::Alt),
            w(5.4, 7.4),
        ),
        OskKey::Space => (
            t("bigpicture.osk.space"),
            None,
            g(GamepadInput::Search),
            None,
        ),
        OskKey::Enter => (t("bigpicture.osk.enter"), None, None, w(5.0, 6.2)),
        OskKey::Escape => (t("bigpicture.osk.esc"), None, None, w(5.0, 6.2)),
        OskKey::Clear => (t("bigpicture.osk.clear"), None, None, w(4.8, 5.8)),
        OskKey::CycleLayout => (
            SharedString::new_static(layout.label()),
            None,
            None,
            w(5.4, 6.6),
        ),
        OskKey::ToggleLayer => (
            t(match layer {
                OskLayer::Alpha | OskLayer::Upper => "bigpicture.osk.symbols",
                OskLayer::Symbols => "bigpicture.osk.accents",
                OskLayer::Accents => "bigpicture.osk.letters",
            }),
            None,
            g(GamepadInput::NextPage),
            w(5.2, 6.6),
        ),
        OskKey::Done => (
            match matches {
                Some(n) => t_args("bigpicture.osk.done", &[("count", n.to_string().as_str())]),
                None => t("bigpicture.hint.done"),
            },
            Some(IconName::Check),
            None,
            w(10.5, 14.0),
        ),
    }
}

pub fn osk_key_colors(
    key: OskKey,
    focused: bool,
    shift_on: bool,
    c: Colors,
) -> (Hsla, Hsla, Hsla, Option<Hsla>) {
    if focused {
        return (c.primary, c.ring, c.primary_foreground, None);
    }
    if matches!(key, OskKey::Char(_))
        && let Some(keys) = c.pack_keys
    {
        let fg = keys.text.hsla();
        return (
            keys.fill.hsla(),
            fg.opacity(0.22),
            fg,
            Some(keys.hover.hsla()),
        );
    }
    let (base, bg_a, bd_a, fg, hv_a) = if key == OskKey::Done {
        (c.primary, 0.18, 0.55, c.foreground, 0.28)
    } else if shift_on {
        (c.primary, 0.22, 0.68, c.foreground, 0.30)
    } else if matches!(key, OskKey::Char(_)) {
        (c.foreground, 0.095, 0.13, c.foreground, 0.18)
    } else {
        (c.foreground, 0.045, 0.10, c.foreground.opacity(0.86), 0.12)
    };
    (
        base.opacity(bg_a),
        base.opacity(bd_a),
        fg,
        Some(base.opacity(hv_a)),
    )
}

/// Parameters for rendering the shared docked virtual keyboard deck.
pub struct OskDeckProps {
    pub osk: OskState,
    pub query: String,
    pub placeholder: SharedString,
    pub matches: Option<usize>,
    pub is_filename: bool,
    pub recent_strip: Option<AnyElement>,
    pub on_key: OskKeyClick,
}

/// Callback invoked when a recent search chip is clicked.
pub type RecentSearchClick = Rc<dyn Fn(String, &mut Window, &mut App)>;
/// Callback invoked when the Clear button in the recent search strip is clicked.
pub type RecentSearchClear = Rc<dyn Fn(&mut Window, &mut App)>;

/// Render 1-click recent search chips plus `Clear` when a search field is empty.
pub fn render_recent_search_strip(
    recents: &[String],
    id_prefix: &'static str,
    focused_ix: Option<usize>,
    c: Colors,
    on_select: RecentSearchClick,
    on_clear: RecentSearchClear,
) -> Option<AnyElement> {
    if recents.is_empty() {
        return None;
    }
    let clear_ix = recents.len();
    let chip_els = recents.iter().enumerate().map(|(ix, term)| {
        let term_click = term.clone();
        let on_select = on_select.clone();
        let focused = focused_ix == Some(ix);
        let id = SharedString::from(format!("bp-recent-{id_prefix}-{ix}"));
        let (bg, bd, fg, ic_fg) = if focused {
            (
                c.primary,
                c.ring,
                c.primary_foreground,
                c.primary_foreground,
            )
        } else {
            (
                c.foreground.opacity(0.08),
                c.border.opacity(0.5),
                c.foreground.opacity(0.88),
                c.muted_foreground,
            )
        };
        bp_h_box(99.0, bg, bd)
            .id(id)
            .role(Role::Button)
            .aria_selected(focused)
            .px_3()
            .py_1()
            .gap_1p5()
            .text_xs()
            .font_semibold()
            .text_color(fg)
            .cursor_pointer()
            .hover(|s| {
                s.bg(c.primary.opacity(0.22))
                    .border_color(c.primary.opacity(0.55))
            })
            .child(Icon::new(IconName::Clock).xsmall().text_color(ic_fg))
            .child(SharedString::from(term.clone()))
            .on_click(move |_, window, cx| on_select(term_click.clone(), window, cx))
    });
    let clear_focused = focused_ix == Some(clear_ix);
    let (clr_bg, clr_bd, clr_fg) = if clear_focused {
        (c.primary, c.ring, c.primary_foreground)
    } else {
        (
            c.foreground.opacity(0.04),
            c.border.opacity(0.4),
            c.muted_foreground,
        )
    };
    let clear_btn = bp_h_box(99.0, clr_bg, clr_bd)
        .id(SharedString::from(format!("bp-recent-clear-{id_prefix}")))
        .role(Role::Button)
        .aria_selected(clear_focused)
        .px_2p5()
        .py_1()
        .text_xs()
        .font_semibold()
        .text_color(clr_fg)
        .cursor_pointer()
        .hover(|s| s.bg(c.foreground.opacity(0.12)).text_color(c.foreground))
        .child(t("bigpicture.osk.clear"))
        .on_click(move |_, window, cx| on_clear(window, cx));
    Some(
        h_flex()
            .w_full()
            .gap_1p5()
            .items_center()
            .flex_wrap()
            .child(
                div()
                    .text_xs()
                    .font_semibold()
                    .text_color(c.muted_foreground)
                    .child(t("bigpicture.search.recent")),
            )
            .children(chip_els)
            .child(clear_btn)
            .into_any_element(),
    )
}

/// Render the docked 10-foot OSK deck over the bottom of Big Picture.
pub fn render_osk_deck(props: OskDeckProps, c: Colors, m: Metrics, cx: &App) -> AnyElement {
    let OskDeckProps {
        osk,
        query,
        placeholder,
        matches,
        is_filename,
        recent_strip,
        on_key,
    } = props;
    let kind = active_kind(cx);
    let mut c = c;
    if irori_ui::theme::system_contrast(cx) {
        c.pack_keys = None;
    }
    let rows = osk.rows();
    let key_h = if m.compact { 2.45 } else { 2.9 };

    let row_els = rows.iter().enumerate().map(|(ri, row)| {
        h_flex()
            .w_full()
            .gap(rems(0.42))
            .children(row.iter().enumerate().map(|(ci, &key)| {
                let focused = osk.recent_ix.is_none() && ri == osk.row && ci == osk.col;
                let is_char = matches!(key, OskKey::Char(_));
                let shift_on = key == OskKey::Shift && osk.layer == OskLayer::Upper;
                let (label, icon, shortcut, fixed_w) =
                    osk_key_spec(key, osk.layout, osk.layer, matches, kind, m.compact);
                let aria = if label.is_empty() {
                    t("bigpicture.osk.backspace")
                } else {
                    label.clone()
                };
                let (bg, border, fg, hover_bg) = osk_key_colors(key, focused, shift_on, c);
                let (badge_bg, badge_fg) = if focused {
                    (
                        c.primary_foreground.opacity(0.18),
                        c.primary_foreground.opacity(0.92),
                    )
                } else {
                    (c.foreground.opacity(0.10), c.muted_foreground.opacity(0.92))
                };
                let on_key = on_key.clone();
                bp_h_box(0.55, bg, border)
                    .id(SharedString::from(format!("bp-osk-{ri}-{ci}")))
                    .role(Role::Button)
                    .aria_label(aria)
                    .aria_selected(focused)
                    .when(focused, |d| d.aria_active_descendant().shadow_md())
                    // Keep controller focus visible even if the author matched the accent.
                    .when(focused && c.pack_keys.is_some(), |d| {
                        d.border_2().border_color(c.primary_foreground)
                    })
                    .map(|d| match fixed_w {
                        Some(w) => d.flex_shrink_0().w(rems(w)),
                        None => d.flex_1().min_w_0(),
                    })
                    .h(rems(key_h))
                    .px_2()
                    .gap_1p5()
                    .justify_center()
                    .border_b_2()
                    .cursor_pointer()
                    .font_semibold()
                    .map(|d| if is_char { d.text_lg() } else { d.text_sm() })
                    .text_color(fg)
                    .when_some(hover_bg, |d, hbg| {
                        d.hover(move |s| {
                            let s = s.bg(hbg);
                            if is_char && c.pack_keys.is_some() {
                                s.border_color(fg)
                            } else {
                                s
                            }
                        })
                    })
                    .when_some(icon, |d, ic| d.child(Icon::new(ic).small()))
                    .when(!label.is_empty(), |d| d.child(label))
                    .when_some(shortcut, |d, glyph| {
                        d.child(
                            bp_tag(SharedString::new_static(glyph), badge_bg, badge_fg)
                                .px_1p5()
                                .rounded(rems(0.3))
                                .font_bold(),
                        )
                    })
                    .on_click(move |_, window, cx| on_key(ri, ci, key, window, cx))
            }))
    });

    let layer_tag = match osk.layer {
        OskLayer::Alpha => "abc",
        OskLayer::Upper => "ABC",
        OskLayer::Symbols => "123",
        OskLayer::Accents => "áéç",
    };
    let empty = query.is_empty();
    let (box_bd, icon_fg) = if empty {
        (c.border.opacity(0.8), c.muted_foreground)
    } else {
        (c.primary.opacity(0.65), c.primary)
    };
    let header_icon = if is_filename {
        IconName::Pencil
    } else {
        IconName::Search
    };
    let deck_aria = if is_filename {
        t("bigpicture.picker.filename_placeholder")
    } else {
        t("bigpicture.chip.search")
    };
    let header = h_flex()
        .w_full()
        .gap_2p5()
        .items_center()
        .child(
            bp_h_box(0.65, c.background.opacity(0.72), box_bd)
                .flex_1()
                .min_w_0()
                .h(rems(2.9))
                .px_3p5()
                .gap_2p5()
                .child(Icon::new(header_icon).small().text_color(icon_fg))
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap_0p5()
                        .text_lg()
                        .map(|d| {
                            if empty {
                                d.text_base()
                                    .text_color(c.muted_foreground)
                                    .child(placeholder)
                            } else {
                                d.font_semibold()
                                    .text_color(c.foreground)
                                    .child(div().min_w_0().truncate().child(query))
                                    .child(
                                        div().w(px(2.5)).h(rems(1.25)).rounded_full().bg(c.primary),
                                    )
                            }
                        }),
                )
                .child(
                    bp_tag(
                        SharedString::new_static(layer_tag),
                        c.foreground.opacity(0.08),
                        c.muted_foreground,
                    )
                    .rounded(rems(0.35))
                    .font_bold(),
                ),
        )
        .when_some(matches.map(format_match_count), |d, label| {
            d.child(
                bp_h_box(0.65, c.foreground.opacity(0.08), c.border.opacity(0.5))
                    .w_auto()
                    .flex_shrink_0()
                    .h(rems(2.9))
                    .px_3p5()
                    .text_sm()
                    .font_semibold()
                    .text_color(c.foreground.opacity(0.88))
                    .child(label),
            )
        });

    let deck = bp_v_box(
        1.05,
        crate::tab_rail::bp_modal_surface(c, 0.92, 0.92, cx),
        c.foreground.opacity(0.14),
    )
    .id("bp-osk")
    .role(Role::Dialog)
    .aria_label(deck_aria)
    .max_w(rems(if m.compact { 46.0 } else { 54.0 }))
    .px(rems(if m.compact { 1.0 } else { 1.4 }))
    .py(rems(if m.compact { 0.85 } else { 1.05 }))
    .gap(rems(0.75))
    .shadow_2xl()
    .child(header)
    .when_some(recent_strip, |d, strip| d.child(strip))
    .child(v_flex().w_full().gap(rems(0.42)).children(row_els));

    h_flex()
        .absolute()
        .left_0()
        .right_0()
        .bottom(rems(m.hints + 0.65))
        .px(rems(m.gutter))
        .justify_center()
        .child(rise_in(SharedString::new_static("bp-osk-dock"), deck, 16.))
        .into_any_element()
}
