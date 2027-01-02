use super::*;
use crate::host::focus_zones::{self, ZoneSlot};
use gpui_kit::{EntityId, component::input::Input};
#[derive(Clone)]
struct Moving(EntityId, u64, Card, SharedString);
impl Render for Moving {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .bg(cx.theme().secondary)
            .p_2()
            .rounded_lg()
            .child(self.3.clone())
    }
}
impl Deck {
    fn title_bar(&self, d: Div, selected: Option<Card>, cx: &App) -> Div {
        let dashboard = self.panel.desk.presentation() == Presentation::Dashboard;
        let title = selected.map_or_else(|| t("addons.widgets.empty"), |c| self.title(c));
        let console = self.panel.desk.shelf.console;
        d.child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_semibold()
                .text_lg()
                .when(dashboard, |d| {
                    d.bg(cx.theme().background.opacity(0.84))
                        .text_center()
                        .rounded_full()
                        .px_3()
                        .py_1()
                        .shadow_sm()
                })
                .when(console.is_some(), |d| {
                    d.py_3().text_2xl().font_bold().shadow_md()
                })
                .child(title),
        )
    }
    fn controls(&self, cx: &mut Context<Self>) -> Div {
        use Command::*;
        let mut d = h_flex()
            .w_full()
            .min_w_0()
            .flex_wrap()
            .gap_1()
            .items_center();
        let social = self.social(cx);
        let mut count = 0;
        let mut btn = |label: SharedString, on: bool, cmd: Command| {
            count += 1;
            let accent = cx.theme().primary;
            div()
                .id(("shelf-btn", count as usize))
                .role(gpui_kit::Role::Button)
                .keyboard_focusable(cx)
                .cursor_pointer()
                .aria_label(label.clone())
                .rounded_full()
                .bg(if on { accent } else { cx.theme().secondary })
                .text_color(if on {
                    cx.theme().primary_foreground
                } else {
                    cx.theme().foreground
                })
                .hover(move |d| d.border_color(accent))
                .border_1()
                .border_color(cx.theme().border)
                .text_sm()
                .min_h(rems(2.))
                .px_3()
                .flex()
                .justify_center()
                .items_center()
                .child(label)
                .on_click(cx.listener(move |s, _, w, cx| s.act(cmd, w, cx)))
        };
        let n = self.map.pages.len().max(1);
        if !self.folder.is_empty() {
            d = d.child(btn(format!("‹ {}", self.folder).into(), false, Root))
        }
        let console = self.panel.desk.shelf.console;
        if let Some(header) = social {
            d = d.child(header);
        }
        let selected = self
            .cards()
            .iter()
            .find(|c| Some(c.cell) == self.hover)
            .copied()
            .or_else(|| self.active());
        d = self.title_bar(d, selected, cx);
        if !self.editing
            && console.is_none()
            && let Some(card) = selected
        {
            let game = match card.kind {
                Kind::Game(i, _) => Some(i),
                Kind::Personal => self
                    .saved(card)
                    .and_then(|p| self.map.targets.get(&p.target).copied()),
                _ => None,
            };
            if let Some(game) = game.and_then(|i| self.games.get(i)) {
                let store = crate::host::i18n::runner_name(game.runner_ref());
                d = d.child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .max_w(rems(10.))
                        .truncate()
                        .child(store),
                );
            }
        }
        if n > 1 {
            d = d
                .child(btn("‹".into(), false, Back))
                .child(
                    div()
                        .text_sm()
                        .px_1()
                        .child(format!("{} / {n}", self.page + 1)),
                )
                .child(btn("›".into(), false, Next))
        }
        if !self.editing {
            if console.is_some_and(|s| s.immersive) {
                d = d.child(btn(t("library.toolbar.filters"), false, Toolbar));
            }
            if !crate::host::models::viewer_mode(cx) {
                d = d.child(btn(t("settings.common.edit"), false, Edit))
            }
            return d;
        }
        d = d
            .when(!self.undo.is_empty(), |d| {
                d.child(btn("↶".into(), false, Undo))
            })
            .when(!self.redo.is_empty(), |d| {
                d.child(btn("↷".into(), false, Redo))
            })
            .child(btn(t("ui.settings_transfer.cancel"), false, Cancel))
            .child(btn(t("ui.journal.save"), true, Save));
        let mut bar = h_flex().w_full().gap_1().flex_wrap().items_center();
        if let Some(err) = &self.error {
            bar = bar.child(div().text_sm().child(err.clone()))
        }
        if self.linking.is_some() {
            bar = bar.child(t("addons.shelf.target"))
        } else if self.carry.is_some() {
            bar = bar
                .child(t("addons.widgets.place"))
                .child(btn("×".into(), false, Move))
        } else if let Some(c) = self.active() {
            let p = self.place(c);
            let (a, b) = plan::SIZES.get(p.size as usize).copied().unwrap_or((1, 1));
            if c.kind != Kind::Empty {
                bar = bar.child(btn(t("ui.library_folders.move_confirm"), false, Move));
                if p.item != Item::Space {
                    bar = bar.child(btn(format!("{a} × {b}").into(), false, Size))
                }
                if c.saved.is_some() {
                    bar = bar.child(btn(t("settings.store_sandbox.reset"), false, Remove))
                } else {
                    bar = bar.child(btn(t("addons.shelf.pin"), false, Pin))
                }
            } else {
                bar = bar.child(btn(t("addons.shelf.reserve"), false, Reserve));
                if self.folder.is_empty() {
                    bar = bar
                        .child(div().w(rems(8.)).child(Input::new(&self.name)))
                        .child(btn(t("addons.shelf.folder"), false, NewFolder))
                }
            }
            if matches!(p.item, Item::Game(_) | Item::Media | Item::Space) {
                bar = bar.child(btn("GIF · WebP".into(), false, Media));
                if !p.art.is_empty() || self.inherited_art(c).is_some() {
                    bar = bar
                        .child(btn(
                            if p.crop {
                                t("addons.label.fill")
                            } else {
                                t("ui.media.fit")
                            },
                            false,
                            Fit,
                        ))
                        .child(btn(
                            edit::mode_name(p.play),
                            p.play != Playback::Inherit,
                            Play,
                        ));
                    if matches!(p.item, Item::Game(_))
                        && (!p.art.is_empty() || p.crop || p.play != Playback::Inherit)
                    {
                        bar = bar.child(btn(t("addons.widgets.restore"), false, ClearArt))
                    }
                    if !crate::host::models(cx)
                        .settings
                        .read(cx)
                        .app
                        .ui
                        .animated_artwork
                        .animates(true)
                    {
                        bar = bar.child(div().text_sm().child(format!(
                            "{} · {}",
                            t("settings.field.ui_animated_artwork.label"),
                            t("settings.option.animated_artwork.off")
                        )))
                    }
                }
                if p.item == Item::Media {
                    bar = bar
                        .child(btn(t("shell.nav.stats"), p.stats, Action))
                        .child(btn(t("addons.shelf.target"), !p.target.is_empty(), Target));
                }
            } else if matches!(p.item, Item::Folder(_)) {
                bar = bar
                    .child(btn(t("ui.notify.action_open"), true, Folder))
                    .child(div().w(rems(8.)).child(Input::new(&self.name)))
                    .child(btn(t("addons.mix.rename"), false, NewFolder))
            }
        }
        v_flex().w_full().gap_1().child(d).child(bar)
    }

    fn card(
        &self,
        c: Card,
        step: f32,
        gap: f32,
        frame: Option<art::Frame>,
        radii: (gpui_kit::Pixels, gpui_kit::Pixels),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (radius, unit) = radii;
        let (x, y) = c.origin(self.cols);
        let (width, height) = (step * c.w as f32 - gap, step * c.h as f32 - gap);
        let accent = cx.theme().primary;
        let style = self.panel.desk.shelf;
        let active = self.selected == c.cell && self.usable(c);
        let reserved = self.saved(c).is_some_and(|p| p.item == Item::Space);
        let label = self.title(c);
        let base = div()
            .absolute()
            .top(rems(step * y as f32))
            .left(rems(step * x as f32))
            .w(rems(width))
            .h(rems(height));
        if (reserved || c.kind == Kind::Empty) && !self.editing {
            return base
                .flex()
                .items_center()
                .justify_center()
                .text_color(cx.theme().muted_foreground)
                .child(
                    div()
                        .rounded_full()
                        .size_5()
                        .shadow_md()
                        .bg(cx.theme().background)
                        .border_2()
                        .border_color(cx.theme().secondary),
                )
                .into_any_element();
        }
        let stage = self.panel.desk.stage.as_deref();
        let mask = stage.map_or(Mask::Native, |s| s.mask);
        let radius = if style.format == CardFormat::Round
            && matches!(c.kind, Kind::Game(..))
            && c.w == c.h
        {
            unit * (width * 0.5)
        } else if mask == Mask::Native {
            radius
        } else {
            radius.max(unit * (width.min(height) * 0.18).min(2.25))
        };
        let content = self.visual(c, width, frame, radius, cx);
        let mut tile = art::mask(div().relative().size_full(), mask, radius)
            .when(stage.is_some_and(|s| s.shadow), |d| {
                d.shadow(crate::host::surface::elevation_shadow(cx))
            })
            .overflow_hidden()
            .when(
                active && self.panel.desk.presentation().games_first(),
                |el| el.shadow_lg(),
            )
            .border(art::BORDER)
            .border_color(if active { accent } else { cx.theme().border })
            .bg(if style.tint {
                accent.opacity(0.12)
            } else {
                cx.theme().secondary
            })
            .when(matches!(c.kind, Kind::Game(..)), |d| {
                d.p(rems(f32::from(style.matte) * 0.125))
            })
            .child(content);
        if self.editing {
            tile = tile.child(
                div()
                    .absolute()
                    .inset_0()
                    .when(matches!(c.kind, Kind::Widget(_)), |el| el.occlude())
                    .when(c.saved.is_some(), |d| {
                        d.child(
                            div()
                                .absolute()
                                .right_1()
                                .top_1()
                                .rounded_full()
                                .size_2()
                                .bg(accent),
                        )
                    }),
            );
        }
        if let Some(style) = style.console {
            tile = console::finish(
                tile,
                style,
                radius,
                (active && self.hover.is_none() || self.hover == Some(c.cell)) && !self.editing,
                cx,
            );
        }
        let inner = if (active || (style.on_hover && self.hover == Some(c.cell))) && !self.editing {
            art::effect(tile, c, style, cx)
        } else {
            tile.into_any_element()
        };
        if self.preview || !self.usable(c) {
            return base.child(inner).into_any_element();
        }
        let mut b = art::mask(base, mask, radius)
            .id(("shelf-tile", c.cell))
            .debug_selector(move || format!("shelf-tile-{}", c.cell))
            .role(gpui_kit::Role::Button)
            .aria_label(label.clone())
            .cursor_pointer()
            .hover(move |d| d.bg(accent.opacity(0.4)))
            .on_hover(cx.listener(move |s, on: &bool, _, cx| {
                if *on {
                    s.hover = Some(c.cell)
                } else if s.hover == Some(c.cell) {
                    s.hover = None
                }
                cx.notify()
            }))
            .on_click(cx.listener(move |s, _, w, cx| {
                s.focus.focus(w, cx);
                s.focus_card(c);
                s.activate(c, cx);
                cx.stop_propagation();
                cx.notify()
            }))
            .child(inner);
        if self.editing {
            if c.kind != Kind::Empty {
                b = b.on_drag(
                    Moving(cx.entity_id(), self.generation, c, label),
                    |v, _, _, cx| cx.new(|_| v.clone()),
                )
            }
            b = b
                .drag_over::<Moving>(move |d, _, _, _| d.border_2().border_color(accent))
                .on_drop(cx.listener(move |s, m: &Moving, _, cx| {
                    if m.0 == cx.entity_id() && m.1 == s.generation {
                        s.relocate(m.2, c, cx);
                        cx.stop_propagation();
                        cx.notify()
                    }
                }));
        }
        b.into_any_element()
    }
}

impl Render for Deck {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.preview {
            focus_zones::register_zone(ZoneSlot::Content, &self.focus, w, cx);
            focus_zones::register_default_focus(ZoneSlot::Content, &self.focus, w, cx);
        }
        if self
            .cards()
            .iter()
            .any(|c| matches!(c.kind, Kind::Widget(_)))
            || self.social_index().is_some()
        {
            if self.live.is_none() {
                let state = cx.new(|cx| data::Live::attach(self.panel.clone(), cx));
                cx.observe(&state, |_, _, cx| cx.notify()).detach();
                self.live = Some(state);
            }
            let mut auto = false;
            let mut clock = false;
            for c in self.cards() {
                if let Kind::Widget(i) = c.kind
                    && let Some(t) = self.panel.tiles.get(i)
                {
                    auto |= t.layout.motion
                        && t.parts
                            .iter()
                            .any(|p| matches!(p.source, Source::Slideshow | Source::Latest));
                    clock |= t.parts.iter().any(|p| {
                        p.source == Source::Clock
                            || p.source == Source::Decor && p.value.contains("{time}")
                    });
                }
            }
            auto &= !self.editing && !crate::host::style::reduce_motion(cx);
            let any_game_running = crate::host::models(cx)
                .statuses
                .read(cx)
                .playing()
                .next()
                .is_some();
            if (auto || clock)
                && w.is_visible()
                && w.is_window_active()
                && !any_game_running
                && let Some(live) = &self.live
            {
                live.update(cx, |s, cx| s.tick(auto, cx));
            }
        } else {
            self.live = None
        }
        let console = self.panel.desk.shelf.console;
        let gap = if console.is_some() {
            (self.area.1 * (0.018 + f32::from(self.panel.desk.shelf.gap) * 0.01)).clamp(0.65, 2.4)
        } else {
            0.25 + f32::from(self.panel.desk.shelf.gap) * 0.16
        };
        let inset = if console.is_some_and(|s| s.raised) {
            gap * 2.
        } else {
            0.
        };
        let step = ((self.area.0 + gap - inset) / self.cols as f32)
            .min((self.area.1 + gap - inset) / 3.)
            .max(2.2);
        let moving = self.moving(w, cx);
        let radius = w.rem_size() * (f32::from(self.panel.desk.shelf.radius) * 0.24);
        let mut group = div()
            .relative()
            .flex_shrink_0()
            .w(rems(step * self.cols as f32 - gap))
            .h(rems(step * 3. - gap));
        for &c in self.cards() {
            let frame = moving
                .iter()
                .find(|(cell, _)| *cell == c.cell)
                .map(|(_, frame)| frame.clone());
            group = group.child(self.card(c, step, gap, frame, (radius, w.rem_size()), cx))
        }
        let view = cx.weak_entity();
        let measure = gpui_kit::canvas(
            move |bounds, w, cx| {
                let area = (
                    bounds.size.width / w.rem_size(),
                    bounds.size.height / w.rem_size(),
                );
                if let Some(v) = view.upgrade()
                    && v.read(cx).area != area
                {
                    v.update(cx, |s, _| s.area = area);
                    // Prepaint has already laid out the cards at the old size.
                    w.request_animation_frame();
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
        .size_full();
        v_flex()
            .id("library-shelf")
            .relative()
            .when(console.is_some_and(|s| s.dots), |d| {
                d.bg(cx.theme().secondary).pt_3().child(console::dots(cx))
            })
            .when(!self.preview, |d| {
                d.track_focus(&self.focus)
                    .on_key_down(cx.listener(Self::key))
            })
            .flex_1()
            .w_full()
            .min_h_0()
            .min_w_0()
            .px_4()
            .pb_3()
            .gap_2()
            .when(!self.preview, |d| d.child(self.controls(cx)))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(console.is_some_and(|s| s.raised), |d| {
                        d.bg(cx.theme().background.opacity(0.85))
                            .rounded(rems(3.))
                            .p(rems(gap))
                            .shadow_lg()
                    })
                    .child(measure)
                    .child(group),
            )
    }
}
