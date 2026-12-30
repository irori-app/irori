//! A fictional overview with the actual native layout, cards and tab strip.
//! No GamePage, network operations, per-game settings or library reads.
use super::Sample;
use gpui_kit::{Context, Render, RenderOnce, SharedString};
use std::{cell::Cell, rc::Rc};

use crate::host::{
    components::{CapsuleTab, CapsuleTabs, overview::*},
    i18n::t,
    pack_theme::regions,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, Hsla, InspectorElementId,
    InteractiveElement as _, IntoElement, LayoutId, ParentElement as _, Pixels, Rgba, Styled as _,
    Window, div, px, rems,
};

/// Zoom affects the font and rem spacing. A one-pixel stroke remains one
/// logical pixel at actual size, even when the target uses a larger font.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Scale {
    pub rem: f32,
    pub pixel: f32,
}

#[derive(IntoElement, Clone, PartialEq)]
struct Snapshot {
    width: f32,
    units: Scale,
    sample: Sample,
    colors: (Rgba, Rgba, Hsla),
    game: &'static str,
    language: String,
}

pub(super) fn preview(
    width: f32,
    units: Scale,
    sample: Sample,
    colors: (Rgba, Rgba, Hsla),
    game: &'static str,
) -> AnyElement {
    Snapshot {
        width,
        units,
        sample,
        colors,
        game,
        language: crate::host::i18n::language(),
    }
    .into_any_element()
}

// Keep one measured view for this block. Never store a game, a handler, or
// project history. GPUI drops the state when the preview leaves the window.
struct Overview {
    content: Snapshot,
    metrics: (Pixels, f32, SharedString),
    height: Rc<Cell<Option<Pixels>>>,
}

impl RenderOnce for Snapshot {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let metrics = (
            w.rem_size(),
            w.scale_factor(),
            w.text_style().font_family.clone(),
        );
        let view = w.use_keyed_state("overview-sample", cx, |_, _| Overview {
            content: self.clone(),
            metrics: metrics.clone(),
            height: Default::default(),
        });
        let old = view.read(cx);
        if old.content != self || old.metrics != metrics {
            view.update(cx, |state, _| {
                state.content = self;
                state.metrics = metrics;
                state.height.set(None);
            });
        }
        let height = view.read(cx).height.get();
        super::super::measured_view(view, height, w)
    }
}

impl Render for Overview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Snapshot {
            width,
            units,
            sample,
            colors,
            ..
        } = self.content;
        let measured = self.height.clone();
        v_flex()
            .w_full()
            .min_w_0()
            .on_children_prepainted(move |bounds, _, _| {
                measured.set(bounds.first().map(|b| b.size.height))
            })
            .child(render_overview(
                width,
                units,
                sample,
                colors,
                self.content.game,
                cx,
            ))
    }
}

fn render_overview(
    width: f32,
    units: Scale,
    sample: Sample,
    colors: (Rgba, Rgba, Hsla),
    game: &'static str,
    cx: &App,
) -> AnyElement {
    let scale = units.pixel;
    let (bg, fg, _) = colors;
    let inset = regions::page_pad_x_rem(width);
    let tracks = Tracks::new(width, inset, regions::side_column_rem(width));
    let text = Hsla::from(fg);
    let tile = || panel(bg.into(), cx).border(px(scale));
    let bar = tab_bar(inset).child(
        CapsuleTabs::new("studio-info-tabs")
            .preview(scale, bg.into(), text)
            .child(CapsuleTab::new(t("game.info.tab_overview")).icon(IconName::LayoutDashboard))
            .child(CapsuleTab::new(t("game.info.tab_extras")).icon(IconName::Package)),
    );
    let mut stack = v_flex()
        .w_full()
        .min_w_0()
        .text_base()
        .line_height(gpui_kit::phi())
        .text_color(text)
        .child(bar);
    let message = match sample {
        Sample::Empty => Some("game.info.no_description"),
        Sample::Loading => Some("addons.scene.loading"),
        Sample::Error => Some("bigpicture.status.error"),
        _ => None,
    };
    if let Some(key) = message {
        stack = stack.child(
            v_flex()
                .w_full()
                .px(rems(inset))
                .pt_3()
                .child(tile().p_4().child(t(key))),
        );
    } else {
        let main = main_column(tracks, sample, scale, colors, game, cx);
        let side = inspector(sample.installed(), scale, colors, cx);
        stack = stack.child(tracks.body(main, side, false));
    }
    Scaled {
        child: stack.into_any_element(),
        scale: units.rem,
    }
    .into_any_element()
}

fn main_column(
    tracks: Tracks,
    sample: Sample,
    scale: f32,
    colors: (Rgba, Rgba, Hsla),
    game: &'static str,
    cx: &App,
) -> AnyElement {
    let (bg, fg, accent) = colors;
    let text = Hsla::from(fg);
    let muted = text.opacity(0.86);
    let tile = || panel(bg.into(), cx).border(px(scale));
    let heading = |key| section_title(t(key), text);
    let chip = |number: &'static str, label| {
        mini_capsule(number.into(), t(label), muted, text, cx)
            .border(px(scale))
            .border_color(text.opacity(0.14))
            .bg(text.opacity(0.055))
    };
    let chips = h_flex()
        .w_full()
        .flex_wrap()
        .gap_1p5()
        .child(chip("—", "game.info.last_played"))
        .child(chip("0", "game.panel.sessions"));
    let play = card(
        tile(),
        card_header(
            t("game.info.playtime"),
            Some((IconName::Clock, accent)),
            [],
            muted,
            cx,
        ),
        card_value(t("game.info.not_played"), text, cx),
        chips.into_any_element(),
    )
    .debug_selector(|| "focus-bento-playtime".into());
    let duration = card(
        tile(),
        card_header("HowLongToBeat", None, [], muted, cx),
        div()
            .text_sm()
            .child(t(if sample == Sample::Offline {
                "game.hltb.search_failed"
            } else {
                "game.hltb.none_found"
            }))
            .into_any_element(),
        div().into_any_element(),
    );
    let summary = tracks.grid(vec![play.into_any_element(), duration.into_any_element()]);
    let description = if sample == Sample::Long {
        "Dawn · The ruins of the last kingdom beyond the northern ocean. Clouds above a quiet valley."
    } else {
        "Clouds above a quiet valley."
    };
    let about = tile()
        .debug_selector(|| "game-about-card".into())
        .p_4()
        .gap_3()
        .child(heading("game.info.tab_about"))
        .child(div().text_base().child(description))
        .child(
            div()
                .text_sm()
                .text_color(muted)
                .child(format!("{game}    ·    Orion    ·    2026")),
        );
    let history = tile()
        .debug_selector(|| "game-timeline".into())
        .p_4()
        .gap_3()
        .child(
            h_flex()
                .w_full()
                .items_center()
                .gap_3()
                .flex_wrap()
                .child(
                    heading("game.timeline.title")
                        .flex_1()
                        .min_w(rems(11.))
                        .max_w_full()
                        .truncate(),
                )
                .child(div().size_5().child("☆"))
                .child(
                    CapsuleTabs::new("studio-timeline")
                        .preview(scale, bg.into(), text)
                        .child(CapsuleTab::new(t("game.timeline.view_days")))
                        .child(CapsuleTab::new(t("game.timeline.view_sessions")))
                        .child(CapsuleTab::new(t("game.timeline.view_journal"))),
                ),
        )
        .child(
            h_flex()
                .w_full()
                .gap_3()
                .flex_wrap()
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .text_color(muted)
                        .child(t("game.timeline.empty")),
                )
                .child(
                    div()
                        .text_xs()
                        .rounded_full()
                        .border(px(scale))
                        .border_color(muted)
                        .px_2()
                        .h_5()
                        .flex()
                        .items_center()
                        .child(t("game.timeline.write_journal_note")),
                ),
        );
    let main = v_flex()
        .w_full()
        .gap_5()
        .child(summary)
        .child(about)
        .child(history);

    main.into_any_element()
}

fn inspector(installed: bool, scale: f32, colors: (Rgba, Rgba, Hsla), cx: &App) -> AnyElement {
    let (bg, fg, accent) = colors;
    let text = Hsla::from(fg);
    let muted = text.opacity(0.86);
    let tile = || panel(bg.into(), cx).border(px(scale));
    let heading = |key| section_title(t(key), text);
    let row = |key, value: gpui_kit::SharedString| {
        detail_row(t(key), div().truncate().child(value), muted)
    };
    let details = tile()
        .debug_selector(|| "game-details".into())
        .px_4()
        .py_3()
        .child(heading("game.info.details").pb_2())
        .child(
            v_flex()
                .w_full()
                .py_1()
                .border_t(px(scale))
                .border_color(muted.opacity(0.25))
                .child(row("game.details.developer", "Studio Alpha".into()))
                .child(row("game.details.publisher", "Publisher Beta".into())),
        )
        .child(
            div()
                .w_full()
                .pt_2()
                .border_t(px(scale))
                .border_color(muted.opacity(0.25))
                .child(div().text_xs().min_h_5().child(t("game.links.title"))),
        );
    let mut setup = tile()
        .debug_selector(|| "game-install-setup".into())
        .p_4()
        .gap_3()
        .child(
            h_flex()
                .w_full()
                .justify_between()
                .gap_2()
                .items_center()
                .child(div().min_w_0().child(heading(if installed {
                    "game.inspector.install_setup"
                } else {
                    "game.inspector.setup"
                })))
                .child(div().text_xs().text_color(accent).child(t(if installed {
                    "bigpicture.shelf.installed"
                } else {
                    "game.hero.not_installed"
                }))),
        );
    if installed {
        setup = setup.child(row("game.info.account", "GOG".into()));
    }
    let setup = setup.child(
        v_flex()
            .w_full()
            .child(row(
                "game.info.cloud_saves",
                t("game.info.saves_not_supported"),
            ))
            .child(row(
                "game.info.offline_play",
                t("game.info.offline_needs_connection"),
            )),
    );
    let side = v_flex().w_full().gap_4();
    let side = if installed {
        side.child(setup).child(details)
    } else {
        side.child(details).child(setup)
    };

    side.into_any_element()
}

// Keep the host window's font size. The child sees the scaled rem during
// layout, hit testing and painting, then GPUI restores the surrounding UI.
pub(super) struct Scaled {
    pub(super) child: AnyElement,
    pub(super) scale: f32,
}

impl IntoElement for Scaled {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for Scaled {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let rem = window.rem_size() * self.scale;
        (
            window.with_rem_size(Some(rem), |w| self.child.request_layout(w, cx)),
            (),
        )
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let rem = window.rem_size() * self.scale;
        window.with_rem_size(Some(rem), |w| {
            self.child.prepaint(w, cx);
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let rem = window.rem_size() * self.scale;
        window.with_rem_size(Some(rem), |w| self.child.paint(w, cx));
    }
}
