use super::commands::label;
use super::*;
use gpui_kit::component::StyledExt as _;
use gpui_kit::{StatefulInteractiveElement as _, px, rgb};
use irori_ui::{components::GameCover, pack_theme::scene};
use scenes::geometry::{Placed, Source};

use super::fit::{Fit, fit};
impl Sheet {
    pub(in super::super) fn canvas(
        &self,
        s: &State,
        w: &mut Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let ws = &s.work;
        let Some(surface) = ws.surface else {
            return div().into_any_element();
        };
        let design = self.preview_design(s);
        let proposal = ws
            .projection
            .upgrade()
            .filter(|_| cx.has_active_drag() && !ws.original);
        let projected = proposal.as_ref().filter(|p| p.preview.is_some());
        let prepared = if ws.original {
            ws.source.as_ref()
        } else {
            projected
                .and_then(|p| p.preview.as_ref())
                .or(ws.prepared.as_ref())
        };
        let Some(PreviewScene {
            doc: prepared,
            choices,
        }) = prepared
        else {
            return preview::cards(&s.sample, design, cx);
        };
        let big = scenes::target(surface.id) == PackTarget::Bigpicture;
        let target_rem = irori_ui::theme::preview_rem(big, design.draft.desktop.typography, cx)
            .unwrap_or_else(|| w.rem_size().into());
        let (sample_width, height) = ws.sample_size(s.width, target_rem);
        let viewport = samples::viewport(sample_width, ws.zoom, target_rem);
        let facts = ws.motion_facts(sample_width, height, target_rem, ws.audition);
        let Some(plan) = samples::resolve(prepared, viewport, facts, choices, &design.draft, cx)
        else {
            return muted(cx, t("addons.share.wrong")).into_any_element();
        };
        let Fit {
            rem,
            limit,
            display_only,
            actual,
            reveal,
            target_scale,
            scale,
        } = fit(s, w, viewport, facts.usable_rem, plan.height);
        let card_row = samples::row(surface, &design.draft, &plan, viewport, height, cx);
        let policy = scene::safety(w, cx);
        if policy.immediate() {
            ws.play.set(Play::Stop);
        }
        let elapsed = ws.play.get().elapsed();
        let (panel, fg, bg, accent) = ws.swatches.colors(design, big, ws.light && !display_only);
        let selected = projected.map_or(&ws.selected, |p| &p.block);
        let active = plan.get(selected);
        let winner = variant_name(active, choices.overrides.get(selected));
        let focused = samples::focused(&plan, ws);
        let mut animate = false;
        let paint = Paint {
            spacing: plan.spacing,
            display: plan.display,
            prepared,
            colors: (panel, fg, accent),
            units: overview::Scale {
                rem: scale,
                pixel: scale / target_scale,
            },
            card_row,
            focused,
        };
        let render = scene::draw(
            &plan,
            scale,
            |p| {
                sample_block(
                    p,
                    ws,
                    &paint,
                    if display_only {
                        Interaction::Preview("look")
                    } else {
                        Interaction::Select(cx)
                    },
                )
            },
            |p, element| {
                let focus = !display_only
                    && (p.id == focused.unwrap_or(selected) || ws.marked.contains(p.id));
                let mut wrapper =
                    ws.highlight(element, focus, accent, reveal && p.id == selected, actual);
                if projected.is_some() && p.id == selected {
                    wrapper = wrapper.child(gesture::guide(cx));
                } else if !display_only
                    && !ws.original
                    && p.id == selected
                    && ws.pane == Pane::Design
                {
                    if let Some(handle) = resize::move_handle(p, &plan, scale * rem, ws, cx) {
                        wrapper = wrapper.child(handle);
                    }
                    if let Some(handle) = resize::vertical(p, scale * rem, ws, cx) {
                        wrapper = wrapper.child(handle);
                    }
                    if let Some(handle) = resize::handle(
                        p,
                        &plan,
                        prepared.template,
                        facts.usable_rem,
                        scale * rem,
                        ws,
                        cx,
                    ) {
                        wrapper = wrapper.child(handle);
                    }
                }
                if let Some(ms) = elapsed
                    && ws
                        .audition
                        .is_none_or(|event| prepared.template.slot_events(p.kind).contains(&event))
                    && let Some(playback) = plan.playback(
                        p,
                        prepared,
                        facts,
                        ws.audition,
                        prepared.options.intensity.unwrap_or(100),
                        policy,
                    )
                {
                    animate |= ms < u64::from(playback.total_ms());
                    let raw = playback.sample(ms);
                    let f = if p.kind.interactive() {
                        raw.for_control()
                    } else {
                        raw
                    };
                    return scene::apply_frame(wrapper, f, accent, scale);
                }
                wrapper.into_any_element()
            },
        );
        if matches!(ws.play.get(), Play::Running(..)) {
            if animate {
                w.request_animation_frame();
            } else {
                ws.play.set(Play::Stop);
            }
        }
        v_flex()
            .w_full()
            .gap_1()
            .when(!display_only && (ws.canvas_ready() || ws.advanced), |v| {
                let mut bar = if ws.canvas_ready() {
                    self.canvas_tools(ws, active, cx)
                } else {
                    h_flex().w_full()
                };
                if ws.advanced && !ws.expanded && !ws.guides {
                    let name = active
                        .map(|p| label(p.kind))
                        .unwrap_or_else(|| selected.clone().into());
                    bar = bar.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!(
                                "{name}  ·  {winner}  ·  {:.1} rem",
                                facts.usable_rem
                            )),
                    );
                }
                v.child(self.timeline_toggle(bar, ws, cx))
            })
            .children(
                prepared
                    .root
                    .as_ref()
                    .and_then(|root| plan.caption_conflict(root))
                    .map(|(a, b)| muted(cx, format!("{} · {a} / {b}", t("addons.scene.overlap")))),
            )
            .child(Self::stage(
                ws,
                if !display_only && ws.canvas_ready() && ws.guides {
                    focus::grid(render, accent)
                } else {
                    render
                },
                bg,
                limit,
                actual,
                facts.usable_rem * scale,
                cx,
            ))
            .into_any_element()
    }

    fn stage(
        ws: &Workspace,
        render: AnyElement,
        bg: gpui_kit::Rgba,
        limit: f32,
        actual: bool,
        width: f32,
        cx: &Context<Self>,
    ) -> AnyElement {
        div()
            .id("scene-drop-area")
            .debug_selector(|| "scene-drop-area".into())
            .track_scroll(&ws.canvas_scroll)
            .drag_over::<resize::Grip>(|s, _, _, cx| s.border_1().border_color(cx.theme().primary))
            .on_drag_move(cx.listener(Self::preview_size))
            .on_drop(cx.listener(Self::drop_size))
            .w_full()
            .rounded_lg()
            .border_1()
            .border_color(cx.theme().border)
            .h(rems(limit + 0.5))
            .when_else(
                actual,
                |area| area.overflow_x_scroll(),
                |area| area.overflow_x_hidden().justify_center(),
            )
            .overflow_y_scroll()
            .items_start()
            .bg(cx.theme().secondary.opacity(0.4))
            .flex()
            .p_1()
            .child(
                div()
                    .w(rems(width))
                    .min_h_full()
                    .bg(bg)
                    .flex_shrink_0()
                    .child(render),
            )
            .into_any_element()
    }
}

impl Workspace {
    fn highlight(
        &self,
        element: AnyElement,
        focus: bool,
        accent: gpui_kit::Hsla,
        reveal: bool,
        actual: bool,
    ) -> gpui_kit::Div {
        let mut wrapper = div().relative().w_full().min_w_0().child(element);
        // Read the resolved child after layout, including any wrapped text above it.
        // Only a new selection or a scale toggle may move the canvas.
        if reveal {
            let scroll = self.canvas_scroll.clone();
            wrapper = wrapper.on_children_prepainted(move |items, window, app| {
                let Some(item) = items.first() else { return };
                let frame = scroll.bounds();
                let mut offset = scroll.offset();
                let previous = offset;
                if item.top() < frame.top() || item.bottom() > frame.bottom() {
                    offset.y += frame.top() - item.top();
                }
                if actual && (item.left() < frame.left() || item.right() > frame.right()) {
                    offset.x += frame.left() - item.left();
                }
                if offset != previous {
                    scroll.set_offset(offset);
                    window.defer(app, |window, _| window.refresh());
                }
            });
        }
        if focus {
            wrapper = wrapper.child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded_md()
                    .border_2()
                    .border_color(accent),
            );
        }

        wrapper
    }
}

fn variant_name(active: Option<&Placed<'_>>, local: Option<&Style>) -> String {
    match active.map(|n| n.source) {
        Some(Source::Automatic(name)) => format!(
            "{} · {}",
            t("addons.scene.origin.auto"),
            variants::label(name)
        ),
        Some(Source::Selected(name)) => {
            format!("{} · {}", t("addons.scene.selected"), variants::label(name))
        }
        Some(Source::Base) => t("addons.scene.origin.base").to_string(),
        Some(Source::Local) if local.is_some_and(|s| s.gap.is_some()) => {
            t("addons.studio.density").to_string()
        }
        Some(Source::Local) if local.is_some_and(|s| s.order.is_some()) => {
            label(Kind::Cover).to_string()
        }
        Some(Source::Local) => t("settings.display.current_mode").to_string(),
        None => t("settings.art.media_hide").to_string(),
    }
}

pub(super) fn art(height: f32, index: usize) -> gpui_kit::Div {
    use gpui_kit::{linear_color_stop, linear_gradient, relative};
    let (sky, dust, land) = match index {
        1 => (0x162f48, 0x63b8a6, 0x12303d),
        2 => (0x343763, 0xd8a0bb, 0x322946),
        _ => (0x372749, 0xe48252, 0x331f36),
    };
    let radius = height * 0.32;
    div()
        .relative()
        .w_full()
        .h(rems(height))
        .rounded_md()
        .overflow_hidden()
        .bg(linear_gradient(
            175.,
            linear_color_stop(rgb(sky), 0.),
            linear_color_stop(rgb(dust), 0.76),
        ))
        .child(
            div()
                .absolute()
                .left(relative(0.32))
                .top(relative(0.21))
                .size(rems(radius))
                .rounded_full()
                .bg(rgb(0xffe9bc)),
        )
        .child(
            div()
                .absolute()
                .w(relative(1.5))
                .h(relative(0.65))
                .top(relative(0.54))
                .left(relative(-0.7))
                .rounded_full()
                .bg(rgb(land)),
        )
        .child(
            div()
                .absolute()
                .w(relative(1.75))
                .h(relative(0.8))
                .top(relative(0.63))
                .left(relative(0.05))
                .rounded_full()
                .bg(rgb(0x141521)),
        )
}

pub(super) struct Paint<'a> {
    pub spacing: Option<scenes::Spacing>,
    pub display: scenes::Options,
    pub prepared: &'a Prepared,
    pub colors: (gpui_kit::Rgba, gpui_kit::Rgba, gpui_kit::Hsla),
    pub units: overview::Scale,
    pub card_row: Option<irori_ui::pack_theme::cards::CardRow>,
    pub focused: Option<&'a str>,
}

pub(super) enum Interaction<'a, 'b> {
    Select(&'a Context<'b, Sheet>),
    Preview(&'static str),
}

fn sample_title(p: &Placed<'_>, ws: &Workspace, prepared: &Prepared) -> SharedString {
    let facts = ws.facts();
    let title = match (p.kind, ws.sample) {
        (Kind::Title, Sample::Long) => {
            "Solstice · The ruins of the last kingdom beyond the northern ocean".into()
        }
        (Kind::Title, _) => ws.local.title(0, "Solstice"),
        (Kind::Actions, _) => t(if facts.installed {
            "bigpicture.action.play"
        } else {
            "bigpicture.action.install"
        }),
        (Kind::Layer, _) => prepared
            .root
            .as_ref()
            .and_then(|r| r.find(p.id))
            .and_then(|n| n.caption.clone())
            .map(SharedString::from)
            .unwrap_or_default(),
        _ => label(p.kind),
    };
    ws.surface
        .and_then(|s| dashboard::title(s, p.kind))
        .unwrap_or(title)
}

pub(super) fn sample_block(
    p: &Placed<'_>,
    ws: &Workspace,
    paint: &Paint<'_>,
    interaction: Interaction<'_, '_>,
) -> AnyElement {
    let Paint {
        spacing,
        display,
        prepared,
        colors,
        units,
        card_row,
        focused,
    } = *paint;
    let card_row = card_row.map(|row| (row, focused == Some(p.id)));
    let scale = units.rem;
    let (panel, fg, accent) = colors;
    let facts = ws.facts();
    let title = sample_title(p, ws, prepared);
    let id = p.id.to_owned();

    let rail = spacing.filter(|_| scenes::Spacing::sample_rows(p.kind) > 0);
    let inset = if spacing.is_some() {
        rail.map_or(0., |m| m.padding)
    } else {
        p.style.inset.unwrap_or_default()
    };
    let mut sample = div()
        .id(ElementId::Name(format!("sample-{id}").into()))
        .relative()
        .w_full()
        .min_w_0()
        .min_h(rems((p.rect.height - 2. * inset).max(0.) * scale))
        .overflow_hidden()
        .rounded_md()
        .bg(panel)
        .text_color(fg)
        .text_size(rems((0.9 * scale).max(0.55)))
        .line_height(rems((1.1 * scale).max(0.65)))
        .map(|el| match interaction {
            Interaction::Preview(prefix) => el.debug_selector(move || format!("{prefix}-{id}")),
            Interaction::Select(cx) => view::canvas_block(el, ws, &id, cx)
                .role(gpui_kit::Role::Button)
                .aria_label(title.clone())
                .aria_selected(ws.selected == id)
                .cursor_pointer()
                .on_click(cx.listener(move |ed, e: &gpui_kit::ClickEvent, w, cx| {
                    let action = if e.modifiers().shift {
                        Action::Mark(id.clone())
                    } else {
                        Action::Pick(id.clone())
                    };
                    ed.invoke(action, w, cx);
                    cx.stop_propagation();
                })),
        });
    if prepared.template == irori_packs::surfaces::Template::Dashboard {
        return sample
            .child(dashboard::sample(
                ws.surface,
                p.kind,
                title,
                colors,
                units,
                (p.rect.width - 2. * inset) * scale,
            ))
            .into_any_element();
    }
    if let Some(block) = ws.local.sample(p.kind, p.rect.height * scale) {
        return sample.child(block).into_any_element();
    }
    if p.kind == Kind::Information && prepared.template == irori_packs::surfaces::Template::Game {
        let width = p.rect.width - 2. * p.style.inset.unwrap_or_default();
        return sample
            .bg(gpui_kit::transparent_black())
            .child(overview::preview(width, units, ws.sample, colors))
            .into_any_element();
    }
    if p.kind == Kind::Layer {
        let game = if let Some(game) = ws.local.game(0) {
            game.title.as_str()
        } else if matches!(ws.sample, Sample::Long) {
            "Solstice · The ruins of the last kingdom beyond the northern ocean"
        } else {
            "Solstice"
        };
        let tag = irori_ui::pack_theme::scene::badge(
            p.style.badge,
            title,
            game,
            facts.installed,
            facts.achievements.then_some((6, Some(12))),
        );
        return sample
            .bg(gpui_kit::transparent_black())
            .child(tag.draw(scale, p.rect.height - 2. * inset, panel.into(), fg.into()))
            .into_any_element();
    }
    if let Some(state) = samples::status(p.kind, ws.sample) {
        return sample.p_1().child(state).into_any_element();
    }
    if matches!(
        p.kind,
        Kind::Cover | Kind::Hero | Kind::Banner | Kind::Artwork
    ) && facts.media
    {
        sample = sample.child(art(p.rect.height * scale, 0).when(
            matches!(p.kind, Kind::Cover | Kind::Hero) && p.rect.width * scale >= 4.,
            |art| {
                art.child(
                    div()
                        .absolute()
                        .bottom_1()
                        .left_1()
                        .text_color(rgb(0xfff3dc))
                        .text_size(rems((1.05 * scale).max(0.58)))
                        .child("SOLSTICE"),
                )
            },
        ));
    } else if samples::has_cards(p.kind)
        && let Some(card_row) = card_row
    {
        let strip = samples::covers(p, ws, card_row, scale, art, display);
        sample = sample.child(
            v_flex()
                .w_full()
                .min_w_0()
                .child(label(p.kind))
                .child(strip),
        );
    } else if p.kind == Kind::Media && facts.media {
        let mut strip = h_flex().w_full().gap_1();
        for i in 0..3 {
            strip = strip.child(art((p.rect.height * scale - 1.).max(0.65), i).flex_1());
        }
        sample = sample.child(v_flex().child(title).child(strip));
    } else if let Some(metrics) = rail
        && let Some(host) = prepared.template.rail()
    {
        sample = sample.child(rail_sample(host, metrics, p, scale, accent));
    } else if p.kind == Kind::Rows
        && let Some(metrics) = spacing
    {
        sample = sample.child(drawer_sample(metrics.gap, scale, accent));
    } else if p.kind == Kind::Artwork && spacing.is_some() {
        sample = sample.flex().items_center().justify_center().child("★");
    } else if let Some(detail) = host_sample(p.kind, title.clone(), accent, display) {
        sample = sample.child(detail);
    } else if p.kind == Kind::Information {
        sample = sample.child(
            v_flex()
                .gap_1()
                .p_1()
                .child(title)
                .child("Solstice    ·    Orion    ·    2026")
                .child(div().text_color(accent).child("★★★★★    96%")),
        );
    } else if p.kind == Kind::Cover {
        sample = sample.child(
            GameCover::new(Arc::new(irori_core::GameInfo {
                title: "Solstice".into(),
                ..Default::default()
            }))
            .width(rems(p.rect.width * scale))
            .height(rems(p.rect.height * scale))
            .radius(px(4.)),
        );
    } else {
        sample = sample
            .p(rems(0.35 * scale))
            .child(title)
            .when(p.kind == Kind::Actions, |e| {
                e.flex()
                    .items_center()
                    .justify_center()
                    .bg(accent)
                    .text_color(
                        if irori_ui::style::contrast(accent, rgb(0x000000).into())
                            >= irori_ui::style::TEXT_CONTRAST
                        {
                            rgb(0x000000)
                        } else {
                            rgb(0xffffff)
                        },
                    )
            })
            .when(p.kind == Kind::Title, |e| {
                // Retain the readable text floor on a scaled-down monitor.
                // Vertical padding must not inflate a single-line title.
                e.py_0()
                    .text_size(rems((1.7 * scale).max(0.8125)))
                    .line_height(rems((2. * scale).max(0.8125)))
            })
            .when(p.kind == Kind::Banner, |e| e.bg(accent.opacity(0.3)));
    }
    sample.into_any_element()
}

/// Read-only examples. The surrounding block handles selection. No embedded
/// action can open a route, change a setting, invoke a store or contact a host.
fn host_sample(
    kind: Kind,
    title: SharedString,
    accent: gpui_kit::Hsla,
    display: scenes::Options,
) -> Option<AnyElement> {
    if kind == Kind::Filters && display.filter_label.is_some() {
        use gpui_kit::component::{Icon, Sizable as _};
        return Some(
            h_flex()
                .items_center()
                .gap_1()
                .child(Icon::new(gpui_kit::assets::IconName::ListFilter).xsmall())
                .when(display.filter_label == Some(true), |d| {
                    d.child(t("library.toolbar.filters"))
                })
                .into_any_element(),
        );
    }

    let chip = |text: SharedString, active: bool| {
        div()
            .rounded_md()
            .px_2()
            .py_1()
            .child(text)
            .when(active, |d| {
                d.text_color(accent).border_1().border_color(accent)
            })
    };
    match kind {
        Kind::Filters | Kind::Badges => {
            let labels = match kind {
                Kind::Badges => [
                    t("bigpicture.shelf.installed"),
                    "★ 96%".into(),
                    "2026".into(),
                ],
                _ => [
                    title,
                    t("bigpicture.shelf.installed"),
                    t("bigpicture.mods.tab.collections"),
                ],
            };
            Some(
                h_flex()
                    .flex_wrap()
                    .w_full()
                    .min_w_0()
                    .p_1()
                    .gap_1()
                    .children(
                        labels
                            .into_iter()
                            .enumerate()
                            .map(|(i, text)| chip(text, i == 0)),
                    )
                    .into_any_element(),
            )
        }
        Kind::Notice => Some(
            h_flex()
                .w_full()
                .min_w_0()
                .child(
                    v_flex()
                        .min_w_0()
                        .child(t("bigpicture.overlay.unlocked"))
                        .child("Solstice   ·   8 / 12"),
                )
                .into_any_element(),
        ),
        _ => None,
    }
}

/// Non-interactive rows occupy the same slots as the native rail. Selection
/// remains on the surrounding sample, including when the author swaps groups.
fn rail_sample(
    rail: scenes::Rail,
    metrics: scenes::Spacing,
    p: &Placed<'_>,
    scale: f32,
    accent: gpui_kit::Hsla,
) -> impl IntoElement {
    let mut labels = match p.kind {
        Kind::Groups => [
            "settings.sidebar.preferences",
            "settings.sidebar.setup",
            "settings.sidebar.data",
            "settings.sidebar.system",
        ],
        Kind::Links if rail == scenes::Rail::NAVIGATION => [
            "shell.nav.library",
            "shell.nav.downloads",
            "shell.nav.stores",
            "",
        ],
        Kind::Links => [
            "bigpicture.tab.home",
            "bigpicture.tab.library",
            "bigpicture.drawer.mods",
            "",
        ],
        Kind::Shortcuts if rail == scenes::Rail::MENU => [
            "bigpicture.quick.customize",
            "bigpicture.quick.keyboard",
            "bigpicture.quick.save_clip",
            "",
        ],
        _ => [
            "bigpicture.shelf.continue_playing",
            "bigpicture.mods.tab.collections",
            "bigpicture.activity.tab.achievements",
            "",
        ],
    };
    rail.order_groups(&mut labels, p.style.align);
    let count = scenes::Spacing::sample_rows(p.kind);
    let height =
        (p.rect.height - metrics.sample_height(p.kind, 0.) - metrics.padding * 2.) / count as f32;
    v_flex()
        .w_full()
        .min_w_0()
        .gap(rems(metrics.gap * scale))
        .children(labels.into_iter().take(count).enumerate().map(|(i, key)| {
            div()
                .debug_selector(move || format!("studio-rail-{key}"))
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .h(rems(height * scale))
                .px(rems(0.5 * scale))
                .line_height(rems(height * scale))
                .rounded_md()
                .truncate()
                .child(t(key))
                .when(i == 0, |row| row.bg(accent.opacity(0.14)).font_semibold())
        }))
}

fn drawer_sample(radius: f32, scale: f32, accent: gpui_kit::Hsla) -> impl IntoElement {
    v_flex().w_full().gap(rems(0.5 * scale)).children(
        [
            t("bigpicture.tab.home"),
            t("bigpicture.tab.library"),
            t("bigpicture.quick.customize"),
        ]
        .into_iter()
        .enumerate()
        .map(|(index, text)| {
            div()
                .debug_selector(move || format!("studio-drawer-{index}"))
                .h(rems(2.875 * scale))
                .line_height(rems(2.875 * scale))
                .w_full()
                .px(rems(0.75 * scale))
                .rounded(rems(radius * scale))
                .border_1()
                .border_color(accent.opacity(if index == 0 { 1. } else { 0.35 }))
                .truncate()
                .child(text)
        }),
    )
}
