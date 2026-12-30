//! Lightweight styling of one destination at a time. No second project or live profile.
use super::super::projects::STARTERS;
use super::*;
use crate::host::style::KeyboardFocusable as _;
use crate::palette::seed_swatch_colors;
use gpui_kit::{
    Div, ObjectFit, StatefulInteractiveElement as _, StyledImage as _,
    component::{Icon, Sizable as _, StyledExt as _},
    img, relative,
};
mod trial;

#[derive(Default)]
pub(in super::super) struct Look {
    pub(super) cursor: Option<(usize, usize)>,
    pub(super) active: Option<usize>,
    pub(super) previous_original: bool,
    pub(in crate::appearance) market: bool,
    pub(super) local_gallery: Option<Box<irori_packs::share::studio::LocalGallery>>,
    opt_in: [bool; 2],
    resources: gpui_kit::ScrollHandle,
}

/// Named document data, never theme tokens for the editor chrome.
const PALETTES: [(&str, [&str; 4]); 5] = [
    ("Irori", ["#0c0e12", "#141820", "#f1f3f5", "#ff7f45"]),
    ("Lago", ["#09191f", "#112832", "#ebfaf9", "#51dfc2"]),
    ("Íris", ["#151320", "#252138", "#faf6ff", "#c6aaff"]),
    ("Argila", ["#faf5ed", "#eee4d9", "#332621", "#963b23"]),
    ("Arcade", ["#121021", "#251e39", "#fff3df", "#ff9960"]),
];

pub(super) fn palette(index: usize) -> Option<ThemeSeed> {
    let (_, [bg, panel, text, accent]) = *PALETTES.get(index)?;
    Some(ThemeSeed {
        mode: if index == 3 {
            ThemeModePref::Light
        } else {
            ThemeModePref::Dark
        },
        background: bg.into(),
        surface: panel.into(),
        foreground: text.into(),
        accent: accent.into(),
        highlight: None,
    })
}

pub(in super::super) fn sketch(p: Preset, cx: &App) -> Div {
    thumbnail(p, 2.75, cx)
}

// Small, non-interactive layout diagrams. Share the decoded samples with the
// stage instead of building extra scenes, sample libraries or cached views.
pub(in super::super) fn thumbnail(p: Preset, height: f32, cx: &App) -> Div {
    let c = cx.theme();
    let ink = c.foreground;
    let accent = c.primary;
    let base = v_flex()
        .w_full()
        .min_w_0()
        .h(rems(height))
        .overflow_hidden()
        .rounded_md()
        .bg(c.background);
    let line = |w: f32, h: f32, color| {
        div()
            .w(relative(w))
            .h(rems(height * h))
            .rounded_sm()
            .bg(color)
    };
    let text = || {
        v_flex()
            .min_w_0()
            .flex_1()
            .gap(rems(height * 0.075))
            .child(line(0.61, 0.085, ink.opacity(0.78)))
            .child(line(0.9, 0.055, ink.opacity(0.26)))
            .child(line(0.46, 0.12, accent))
    };
    let cover = |fraction: f32| {
        let h = height * fraction;
        img(art::source(preview::sample(0).image(false)))
            .object_fit(ObjectFit::Cover)
            .w(rems(h * 2. / 3.))
            .h(rems(h))
            .rounded_sm()
            .flex_shrink_0()
    };
    let footer = || {
        h_flex().gap_1().w_full().children((0..3).map(|i| {
            div()
                .flex_1()
                .h(rems(height * 0.18))
                .bg(ink.opacity(if i == 0 { 0.24 } else { 0.13 }))
                .rounded_sm()
        }))
    };
    let pad = rems(height * 0.09);
    match p {
        Preset::Blank => base
            .items_center()
            .justify_center()
            .border_1()
            .border_color(c.border)
            .child(Icon::new(I::Plus).text_color(c.muted_foreground)),
        Preset::Cinema => base
            .child(
                img(art::source(preview::sample(0).image(true)))
                    .w_full()
                    .h(rems(height * 0.64))
                    .object_fit(ObjectFit::Cover)
                    .rounded_t_md(),
            )
            .child(div().w_full().px(pad).pt(pad).child(footer())),
        Preset::Compact => base.p(pad).justify_center().child(
            h_flex().gap(pad).w_full().child(cover(0.8)).child(
                v_flex()
                    .min_w_0()
                    .flex_1()
                    .gap(pad)
                    .child(line(0.75, 0.08, ink.opacity(0.78)))
                    .child(line(0.48, 0.06, ink.opacity(0.32)))
                    .child(footer()),
            ),
        ),
        Preset::Showcase => base
            .p(pad)
            .justify_between()
            .child(h_flex().gap(pad).w_full().child(cover(0.50)).child(text()))
            .child(footer()),
    }
}

pub(in super::super) fn tile(
    label: SharedString,
    art: AnyElement,
    active: bool,
    focused: bool,
    cx: &App,
) -> Div {
    let c = cx.theme();
    let primary = c.primary;
    let hover = primary.opacity(0.09);
    v_flex()
        .justify_center()
        .gap_1()
        .p_2()
        .rounded_lg()
        .min_w_0()
        .flex_1()
        .border_1()
        .border_color(if focused {
            c.ring
        } else if active {
            primary
        } else {
            c.border
        })
        .bg(if focused || active {
            primary.opacity(0.12)
        } else {
            c.secondary.opacity(0.72)
        })
        .hover(move |s| s.bg(hover).border_color(primary))
        .child(art)
        .child(
            h_flex()
                .gap_1()
                .justify_center()
                .min_w_0()
                .w_full()
                .text_sm()
                .when(active || focused, |e| {
                    e.child(
                        Icon::new(if active { I::Check } else { I::ChevronRight })
                            .small()
                            .text_color(primary),
                    )
                })
                .child(div().min_w_0().truncate().child(label)),
        )
}

impl Sheet {
    pub(in super::super) fn look_key(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(s) = &mut self.studio else {
            return false;
        };
        if self.busy || s.trying || s.pane != Page::Looks {
            return false;
        }
        if s.look.market {
            return self.market_key(key, w, cx);
        }
        let (mut r, mut c) = s.look.cursor.unwrap_or((0, 0));
        let wide = crate::host::style::visible_size(w).width / w.rem_size() >= compact::WIDE_REM;
        let count = if s.work.surface.is_some() { 8 } else { 4 };
        match key {
            "up" | "down" => {
                let stride = if wide { 2 } else { 4 };
                let offset = if key == "down" {
                    stride
                } else {
                    count - stride
                };
                let next = (r * 4 + c + offset) % count;
                (r, c) = (next / 4, next % 4);
            }
            "left" => c = (c + 3) % 4,
            "right" => c = (c + 1) % 4,
            "enter" | "space" => {
                self.choose_look(r, c, w, cx);
                return true;
            }
            "backspace" => {
                self.history(false, w, cx);
                return true;
            }
            _ => return false,
        }
        if wide {
            s.look.resources.scroll_to_item(1 + r);
        }
        s.look.cursor = Some((r, c));
        s.focus.focus(w, cx);
        cx.notify();
        true
    }

    fn choose_look(&mut self, r: usize, col: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = &mut self.studio else { return };
        if self.busy || s.pane != Page::Looks || s.trying {
            return;
        }
        s.look.cursor = Some((r, col));
        s.focus.focus(w, cx);
        if r == 0
            && let Some(seed) = palette(col)
        {
            let mut next = self.session.current().clone();
            next.draft.desktop.seed = seed;
            if let Err(e) = next.check_options() {
                notify_error(t("addons.share.wrong"), &e, w, cx);
                return;
            }
            self.session.change(|d| *d = next);
        } else if r == 1
            && let Some((_, preset)) = STARTERS.get(col)
            && let Some(surface) = s.work.surface
            && let Some(template) = surface.template()
        {
            let scene = preset.scene(template);
            if scene.prepare(surface.id).is_err() {
                return;
            }
            self.session.change(|d| {
                d.scenes_mut().insert(surface.id.into(), scene);
            });
            s.work.selected.clear();
            s.work.marked.clear();
            s.work.variant = None;
            s.work.shared = false;
            s.work.pane = Pane::Design;
            s.work.event = None;
        }
        s.work.original = false;
        s.work.light = false;
        self.sync_layout(cx);
        self.edit(cx);
    }

    fn look_destinations(
        &self,
        draft: &Draft,
        surface: Option<Surface>,
        cx: &Context<Self>,
    ) -> Div {
        let mut destinations = h_flex()
            .gap_2()
            .flex_wrap()
            .w_full()
            .min_h(rems(1.5))
            .child(
                Icon::new(I::Eye)
                    .small()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .child(t("settings.preview.show")),
            );
        if let Some(current) = surface {
            let targets = available(draft.scope, cx);
            let choices = targets.iter().filter(|item| {
                **item == current
                    || matches!(
                        item.template(),
                        Some(
                            irori_packs::surfaces::Template::Game
                                | irori_packs::surfaces::Template::Home
                        )
                    )
            });
            // A single destination is context, not a switch that resets selection.
            if choices.clone().count() == 1 {
                return destinations.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!("·  {}", crate::labels::label(current))),
                );
            }
            for surface in choices.copied() {
                let owner = cx.entity();
                let btn = CapsuleBtn::new(
                    ElementId::Name(format!("look-{}", surface.id).into()),
                    if current == surface {
                        CapsuleBtnVariant::Outline
                    } else {
                        CapsuleBtnVariant::Ghost
                    },
                );
                let mut btn = btn.btn_icon(I::Monitor);
                btn.label = Some(crate::labels::label(surface));
                btn.toggled = Some(surface == current);
                destinations = destinations.child(btn.off(self.busy).on_press(move |_, w, cx| {
                    owner.update(cx, |ed, cx| {
                        if let Some(s) = &mut ed.studio {
                            s.work.surface = Some(surface);
                            s.work.selected.clear();
                            s.work.original = false;
                            s.work.variant = None;
                            s.work.marked.clear();
                            s.work.shared = false;
                            s.focus.focus(w, cx);
                        }
                        ed.sync_layout(cx);
                        cx.notify();
                    })
                }));
            }
        }
        destinations
    }

    pub(in super::super) fn looks(
        &self,
        s: &State,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut panel = v_flex().min_w_0().w_full().gap_2();
        let draft = &self.session.current().draft;
        let surface = s.work.surface;
        let mut rail = h_flex().gap_1().flex_wrap().w_full();
        let owner = cx.entity();
        let mut gallery = button("look-gallery", t("addons.lab.market"), s.look.market);
        if !s.look.market {
            gallery.variant = CapsuleBtnVariant::Ghost;
        }
        rail = rail.child(
            gallery
                .btn_icon(I::Library)
                .md()
                .off(self.busy)
                .on_press(move |_, w, cx| owner.update(cx, |ed, cx| ed.toggle_market(w, cx))),
        );
        if s.look.market {
            return panel
                .child(rail)
                .child(self.market(s, w, cx))
                .into_any_element();
        }
        let destinations = self.look_destinations(draft, surface, cx);
        if let Some(StudioMixer(open)) = cx.try_global::<StudioMixer>().copied() {
            rail = rail.child(
                CapsuleBtn::ghost("look-mix", t("addons.look.mix"))
                    .btn_icon(I::Layers)
                    .md()
                    .debug("look-mix")
                    .off(self.busy)
                    .on_press(move |_, w, cx| open(None, w, cx)),
            );
        }
        let wide = crate::host::style::visible_size(w).width / w.rem_size() >= compact::WIDE_REM;
        let sample = v_flex()
            .min_w_0()
            .gap_2()
            .child(destinations)
            .child(self.look_sample(s, w, cx));
        let mut groups = v_flex()
            .gap_3()
            .min_w_0()
            .child(rail.border_b_1().border_color(cx.theme().border).pb_2());
        for r in 0..=usize::from(surface.is_some()) {
            let mut grid = v_flex().w_full().gap_2();
            let mut line = h_flex().w_full().min_w_0().gap_2();
            for c in 0..4 {
                let (label, art, active) = if r == 0 {
                    let Some(seed) = palette(c) else {
                        continue;
                    };
                    let Some(colors) = seed_swatch_colors(&seed) else {
                        continue;
                    };
                    let Some((name, _)) = PALETTES.get(c) else {
                        continue;
                    };
                    let active = draft.desktop.seed == seed;
                    (
                        (*name).into(),
                        h_flex()
                            .w_full()
                            .justify_center()
                            .h(rems(1.75))
                            .children(
                                [
                                    colors.background,
                                    colors.surface,
                                    colors.foreground,
                                    colors.accent,
                                ]
                                .into_iter()
                                .enumerate()
                                .map(|(i, color)| {
                                    div()
                                        .size(rems(1.42))
                                        .rounded_full()
                                        .when(i > 0, |el| el.ml(rems(-0.23)))
                                        .bg(color)
                                        .border_1()
                                        .border_color(cx.theme().border)
                                }),
                            )
                            .into_any_element(),
                        active,
                    )
                } else {
                    let Some((key, p)) = STARTERS.get(c) else {
                        continue;
                    };
                    (
                        t(key),
                        sketch(*p, cx).into_any_element(),
                        s.look.active == Some(c),
                    )
                };
                let tag = format!("look-tile-{r}-{c}");
                let card = tile(
                    label.clone(),
                    art,
                    active,
                    s.look.cursor == Some((r, c)) && s.focus.is_focused(w),
                    cx,
                )
                .py_1()
                .id(ElementId::Name(tag.clone().into()))
                .role(gpui_kit::Role::Button)
                .accessibility_id(tag.clone())
                .aria_label(label.clone())
                .tooltip(move |w, cx| crate::host::tooltip::plain(label.clone(), w, cx))
                .aria_selected(active)
                .debug_selector(move || tag.clone())
                .when(!self.busy, |v| {
                    v.keyboard_focusable(cx)
                        .cursor_pointer()
                        .on_click(cx.listener(move |ed, _, w, cx| ed.choose_look(r, c, w, cx)))
                });
                line = line.child(card);
                if wide && c == 1 {
                    grid = grid.child(line);
                    line = h_flex().w_full().min_w_0().gap_2();
                }
            }
            groups = groups.child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap_1()
                    .child(div().text_sm().font_semibold().pb_1().child(t(if r == 0 {
                        "addons.look.palette"
                    } else {
                        "addons.look.styles"
                    })))
                    .child(grid.child(line)),
            );
        }
        if self.fallback.is_some() {
            panel = panel.child(muted(cx, t("addons.studio.copy_fallback")));
        }
        if wide {
            let height =
                (crate::host::style::visible_size(w).height / w.rem_size() - 15.).clamp(12., 52.);
            panel
                .child(
                    h_flex()
                        .w_full()
                        .items_start()
                        .gap_3()
                        .child(
                            groups
                                .w(rems(fit::LOOKS))
                                .flex_shrink_0()
                                .pr_3()
                                .border_r_1()
                                .border_color(cx.theme().border)
                                .id("look-resources")
                                .max_h(rems(height))
                                .overflow_y_scroll()
                                .track_scroll(&s.look.resources),
                        )
                        .child(sample.flex_1()),
                )
                .into_any_element()
        } else {
            panel
                .child(sample.w_full())
                .child(groups.w_full())
                .into_any_element()
        }
    }

    pub(super) fn preview_design<'a>(&'a self, s: &'a State) -> &'a Design {
        if s.trying && s.work.original {
            &s.current
        } else if s.work.original {
            self.session.original()
        } else {
            self.session.current()
        }
    }

    fn look_sample(&self, s: &State, w: &mut Window, cx: &Context<Self>) -> AnyElement {
        if s.work.prepared.is_some() {
            self.canvas(s, w, cx)
        } else {
            let design = self.preview_design(s);
            preview::cards(&s.sample, design, cx)
        }
    }
}

impl State {
    // A gallery only needs the prepared preview. Do not preflight the inspector,
    // assemble a layer tree or allocate a set of editing commands on a palette pick.
    pub(super) fn prepare_look(&mut self, design: &Design, cx: &App) {
        self.look.active = None;
        let list = available(design.draft.scope, cx);
        self.work.choose_surface(design, &list);
        self.work.revision = self.work.revision.wrapping_add(1);
        self.work.projection = Default::default();
        self.work.prepared = None;
        self.work.source = None;
        if self.work.zoom == 0 {
            self.work.zoom = 100;
        }
        let Some(surface) = self.work.surface else {
            return;
        };
        let Some(template) = surface.template() else {
            return;
        };
        let prepare = |d: &Design| {
            d.scenes
                .get(surface.id)
                .and_then(|v| v.prepare(surface.id).ok())
                .or_else(|| {
                    // A new project has no saved scene yet. Show the banner,
                    // cover and palette without inserting a layout in the draft.
                    let sample = if surface.id == "desktop.game" {
                        Preset::Cinema
                    } else {
                        Preset::Compact
                    };
                    sample.scene(template).prepare(surface.id).ok()
                })
                .map(PreviewScene::new)
        };
        if self.trying {
            self.work.source = prepare(&self.current);
        }
        self.work.prepared = prepare(design);
        if let Some(scene) = design.scenes.get(surface.id) {
            self.look.active = STARTERS
                .iter()
                .position(|(_, p)| p.scene(template) == *scene);
        }
    }
}
