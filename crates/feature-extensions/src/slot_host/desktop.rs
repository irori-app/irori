//! Bounded desktop-only panels. A script returns data, never a native view or path.
use super::*;
use UiSlotNode as N;
use gpui_kit::component::{
    StyledExt as _, WindowExt as _, h_flex,
    input::{Input, InputState},
    switch::Switch,
};
use gpui_kit::{ObjectFit, StyledImage as _, div};
use irori_ui::components::ext_slot::{ExtSlotActionFn, ext_slot_action_handler, render_tab_bar};
use irori_ui::components::{
    CapsuleBtn, CapsuleBtnExt as _, ModalShellSpec, art_img, modal_footer, open_modal_shell,
};
use irori_ui::theme::UiColors;

/// Render Quick Access (`bp_overlay`) extension cards without spawning any
/// worker unless an enabled extension subscribes to `slot:bp_overlay`.
pub(super) fn render_bp_overlay_cards(game: Option<&Arc<GameInfo>>, cx: &App) -> AnyElement {
    let slot = UiSlotKind::Named {
        slot_id: "bp_overlay".to_owned(),
    };
    if !has_potential_slot_extension(slot.clone(), cx) {
        return div().into_any_element();
    }
    let game_id = game.map(|g| g.id());
    let scope_key = game_id.as_ref().map_or_else(
        || "bp_overlay".to_owned(),
        |id| format!("bp_overlay:{}", id.key()),
    );
    let Some(sections) = cached_or_fetch(slot, game_id.as_ref(), &scope_key, cx) else {
        return div().into_any_element();
    };
    let cards: Vec<AnyElement> = sections
        .iter()
        .filter_map(|sec| {
            let widget = ui_slot_node_to_widget(&sec.node)?;
            Some(render_ext_slot_widget(
                &format!("bp-ov-{}", sec.ext_id),
                &widget,
                None,
                cx,
            ))
        })
        .collect();
    if cards.is_empty() {
        return div().into_any_element();
    }
    v_flex().w_full().gap_2().children(cards).into_any_element()
}

/// Render a bounded persistent shell region (`"toolbar"` or `"footer"`)
/// contributed via `slot:region_<region>`. Returns `None` with zero worker
/// spawns when suppressed or no enabled extension subscribes.
pub(crate) fn render_shell_region(
    region: &str,
    max_height_px: f32,
    cx: &App,
) -> Option<AnyElement> {
    if is_ext_suppressed(cx) || cx.try_global::<AppState>().is_none() {
        return None;
    }
    let slot_id = format!("region_{region}");
    let slot = UiSlotKind::Named {
        slot_id: slot_id.clone(),
    };
    if !has_potential_slot_extension(slot.clone(), cx) {
        return None;
    }
    let sections = cached_or_fetch(slot, None, &slot_id, cx)?;
    let items: Vec<AnyElement> = sections
        .iter()
        .take(3)
        .filter_map(|sec| {
            let widget = ui_slot_node_to_widget(&sec.node)?;
            Some(render_ext_slot_widget(
                &format!("reg-{region}-{}", sec.ext_id),
                &widget,
                None,
                cx,
            ))
        })
        .collect();
    if items.is_empty() {
        return None;
    }
    Some(
        h_flex()
            .w_full()
            .max_h(gpui_kit::px(max_height_px))
            .overflow_hidden()
            .flex_shrink_0()
            .px_3()
            .py_1()
            .gap_2()
            .items_center()
            .children(items)
            .into_any_element(),
    )
}

/// Wrap `content` with bounded persistent extension `toolbar` and `footer`
/// regions (`min(15% height, 144px)`), skipping when `!allowed` or `vis_h < 384`.
pub fn wrap_shell_regions(content: AnyElement, vis_h: f32, allowed: bool, cx: &App) -> AnyElement {
    if !allowed || vis_h < 384.0 {
        return content;
    }
    let max_h = (vis_h * 0.15).min(144.0);
    let top = render_shell_region("toolbar", max_h, cx);
    let foot = render_shell_region("footer", max_h, cx);
    if top.is_none() && foot.is_none() {
        return content;
    }
    v_flex()
        .size_full()
        .children(top)
        .child(div().flex_1().min_h_0().w_full().child(content))
        .children(foot)
        .into_any_element()
}

/// Render up to 3 compact extension actions in the title bar (`slot:header_actions`).
/// Returns `None` with zero worker spawns when suppressed or unsubscribed.
pub fn render_header_actions(cx: &App) -> Option<AnyElement> {
    if is_ext_suppressed(cx)
        || irori_ui::models::viewer_mode(cx)
        || cx.try_global::<AppState>().is_none()
    {
        return None;
    }
    let slot = UiSlotKind::Named {
        slot_id: "header_actions".to_owned(),
    };
    if !has_potential_slot_extension(slot.clone(), cx) {
        return None;
    }
    let sections = cached_or_fetch(slot, None, "header_actions", cx)?;
    let items: Vec<AnyElement> = sections
        .iter()
        .take(3)
        .filter_map(|sec| {
            let widget = ui_slot_node_to_widget(&sec.node)?;
            Some(render_ext_slot_widget(
                &format!("hdr-act-{}", sec.ext_id),
                &widget,
                None,
                cx,
            ))
        })
        .collect();
    if items.is_empty() {
        return None;
    }
    Some(
        h_flex()
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .children(items)
            .into_any_element(),
    )
}

pub(crate) fn bars(values: &[u16], cx: &App) -> AnyElement {
    let colors = UiColors::of(cx);
    let high = f32::from(values.iter().copied().max().unwrap_or(0).max(1));
    let bars =
        h_flex()
            .w_full()
            .h(rems(3.5))
            .items_end()
            .gap_1()
            .children(values.iter().take(28).map(|v| {
                div()
                    .flex_1()
                    .min_w_0()
                    .rounded_sm()
                    .h(rems(0.12 + 3.3 * f32::from(*v) / high))
                    .bg(if *v == 0 {
                        colors.hairline
                    } else {
                        colors.primary
                    })
            }));
    let numbers = h_flex()
        .w_full()
        .gap_1()
        .children(values.iter().take(28).map(|v| {
            div()
                .flex_1()
                .min_w_0()
                .text_xs()
                .truncate()
                .child(v.to_string())
        }));
    v_flex()
        .w_full()
        .gap_1()
        .child(bars)
        .child(numbers)
        .into_any_element()
}

pub(super) fn table_line(values: &[String], header: bool, cx: &App) -> AnyElement {
    let c = UiColors::of(cx);
    let line = h_flex()
        .w_full()
        .gap_2()
        .p_2()
        .text_sm()
        .border_b_1()
        .border_color(c.hairline);
    let line = if header {
        line.font_semibold().bg(c.muted_bg)
    } else {
        line
    };
    line.children(
        values
            .iter()
            .map(|s| div().min_w_0().flex_1().w_0().truncate().child(s.clone())),
    )
    .into_any_element()
}

fn summary(owner: &str, source: &str, id: &str, cx: &App) -> AnyElement {
    let (_, data) = crate::ext_collections::current_with_rev(cx);
    let Some(entry) = data
        .iter()
        .find(|c| c.ext_id == source && c.id == id && (c.public || owner == source))
    else {
        return div().into_any_element();
    };
    let mut body = v_flex()
        .w_full()
        .gap_2()
        .child(heading_xs(entry.name.clone(), cx));
    if let Some(n) = entry.metric {
        body = body.child(div().text_xl().font_semibold().child(n.to_string()));
    }
    if let Some(value) = &entry.value
        && entry.metric.map(|n| n.to_string()).as_ref() != Some(value)
    {
        body = body.child(muted_xs(value.clone(), cx));
    }
    if entry.metric == Some(0) && entry.caption.is_none() {
        body = body.child(muted_xs(t("addons.widgets.empty"), cx));
    }
    if let Some(note) = &entry.caption {
        body = body.child(muted_xs(note.clone(), cx));
    }
    if owner == source && !entry.game_keys.is_empty() {
        body = body.child(super::suggestions::review_control(source, id, cx));
    }
    if !entry.series.is_empty() {
        body = body.child(bars(&entry.series, cx));
    }
    body.into_any_element()
}

fn cover(source: &str, id: &str, index: u8, hero: bool, cx: &mut App) -> Option<AnyElement> {
    let (_, data) = crate::ext_collections::current_with_rev(cx);
    let entry = data.iter().find(|c| c.ext_id == source && c.id == id)?;
    let key = entry.thumbnails.get(usize::from(index))?;
    let (store, name) = key.split_once(':')?;
    let id = GameId::new(irori_core::Runner::from_id(store)?, name);
    let lib = models(cx).library.read(cx);
    let game = lib.snapshot.get(&id)?.clone();
    if game.store_hidden || lib.user.hidden.contains(key) {
        return None;
    }
    let url = if hero {
        game.hero_art()
    } else {
        game.cover_art()
    };
    let mut tile = v_flex().w_full().min_w_0().gap_1();
    if let Some(img) = url.and_then(|url| art_img(url, if hero { 480 } else { 200 }, false, cx)) {
        let frame = if hero {
            div().w_full()
        } else {
            div().w(rems(7.33)).max_w_full()
        };
        tile = tile.child(
            frame
                .h(rems(if hero { 8. } else { 11. }))
                .rounded_lg()
                .overflow_hidden()
                .child(img.size_full().rounded_lg().object_fit(if hero {
                    ObjectFit::Cover
                } else {
                    ObjectFit::Contain
                })),
        );
    }
    Some(
        tile.child(div().text_sm().truncate().child(game.title.clone()))
            .into_any_element(),
    )
}

fn panel_columns(node: &N, children: usize, width: f32) -> usize {
    let limit = if width < 42.0 {
        1
    } else if width < 57.0 {
        2
    } else if width < 74.0 {
        3
    } else {
        4
    };
    let requested = match node {
        N::Grid { columns, .. } => usize::from(*columns),
        _ => children,
    };
    requested.clamp(1, limit)
}

impl SidebarSlotPageView {
    fn callback(cx: &Context<Self>) -> ExtSlotActionFn {
        let weak = cx.entity().downgrade();
        ext_slot_action_handler(move |id, w, cx| {
            if let Some(entity) = weak.upgrade() {
                entity.update(cx, |this, cx| this.dispatch_action(id, w, cx))
            }
        })
    }

    pub(super) fn panel(
        &mut self,
        node: &N,
        position: &mut usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        *position += 1;
        let key = ElementId::Name(format!("desktop-panel-{}-{}", self.ext_id, position).into());
        let colors = UiColors::of(cx);
        match node {
            N::Card { children, .. } | N::Column { children } | N::List { children } => {
                let mut body = v_flex().w_full().min_w_0().gap_3();
                if let N::Card { title, .. } = node {
                    body = body
                        .bg(colors.secondary)
                        .p_4()
                        .border_1()
                        .border_color(colors.hairline)
                        .rounded_xl();
                    if let Some(label) = title {
                        body = body.child(div().text_lg().font_semibold().child(label.clone()));
                    }
                }
                for child in children {
                    body = body.child(self.panel(child, position, w, cx));
                }
                body.into_any_element()
            }
            N::Grid { children, .. } | N::Row { children } => {
                let cols = panel_columns(
                    node,
                    children.len(),
                    crate::slots_prefs::viewport_width_rems(w),
                );
                let mut grid = v_flex().w_full().gap_3();
                for chunk in children.chunks(cols) {
                    let mut row = h_flex().w_full().items_start().gap_3();
                    for item in chunk {
                        row = row.child(
                            div()
                                .flex_1()
                                .w_0()
                                .min_w_0()
                                .child(self.panel(item, position, w, cx)),
                        );
                    }
                    for _ in chunk.len()..cols {
                        row = row.child(div().flex_1().w_0());
                    }
                    grid = grid.child(row);
                }
                grid.into_any_element()
            }
            N::Transfer => {
                if irori_ui::models::viewer_mode(cx) {
                    return div().into_any_element();
                }
                self.bridge
                    .get_or_insert_with(|| cx.new(|_| bridge::Transfer::default()))
                    .clone()
                    .into_any_element()
            }
            N::Table { headers, rows } => v_flex()
                .w_full()
                .child(table_line(headers, true, cx))
                .children(rows.iter().map(|row| table_line(row, false, cx)))
                .into_any_element(),
            N::Chart { label, values } => v_flex()
                .gap_2()
                .child(heading_xs(label.clone(), cx))
                .child(bars(values, cx))
                .into_any_element(),
            N::Summary { source, collection } => summary(&self.ext_id, source, collection, cx),
            N::Cover {
                collection,
                index,
                hero,
            } => cover(&self.ext_id, collection, *index, *hero, cx)
                .unwrap_or_else(|| div().into_any_element()),
            N::Shortcut { source, command } => {
                let Some(cmd) = commands::palette_commands(cx)
                    .into_iter()
                    .find(|v| &v.ext == source && &v.id == command)
                else {
                    return div().into_any_element();
                };
                gpui_kit::component::button::Button::new(key)
                    .rounded(irori_ui::components::CAPSULE_RADIUS)
                    .label(format!("{} · {}", cmd.ext, cmd.label))
                    .on_click(move |_, w, cx| commands::run_palette_command(cmd.clone(), w, cx))
                    .into_any_element()
            }
            N::Guide { label, .. } => {
                let ext = self.ext_id.clone();
                let guide = node.clone();
                gpui_kit::component::button::Button::new(key)
                    .rounded(irori_ui::components::CAPSULE_RADIUS)
                    .label(label.clone())
                    .on_click(move |_, w, cx| show_guide(&ext, &guide, w, cx))
                    .into_any_element()
            }
            N::Tabs {
                active,
                tabs,
                content,
            } => {
                let labels: Vec<_> = tabs
                    .iter()
                    .map(|t| (t.id.clone(), t.label.clone().into()))
                    .collect();
                let header = render_tab_bar(
                    &self.ext_id,
                    *position,
                    active,
                    &labels,
                    &Some(Self::callback(cx)),
                );
                v_flex()
                    .w_full()
                    .gap_2()
                    .child(header)
                    .child(self.panel(content, position, w, cx))
                    .into_any_element()
            }
            N::Toggle {
                checked,
                label,
                action_id,
            } => {
                let id = action_id.clone();
                h_flex()
                    .gap_2()
                    .min_h(rems(2.))
                    .child(Switch::new(key).checked(*checked).on_click(cx.listener(
                        move |this, _: &bool, w, cx| this.dispatch_action(id.clone(), w, cx),
                    )))
                    .child(div().text_sm().min_w_0().truncate().child(label.clone()))
                    .into_any_element()
            }
            N::Input { label, action_id } => {
                let (_, field) = self.fields.entry(action_id.clone()).or_insert_with(|| {
                    (
                        label.clone(),
                        cx.new(|cx| InputState::new(w, cx).placeholder(label.clone())),
                    )
                });
                let field = field.clone();
                let input = Input::new(&field);
                let ext = self.ext_id.clone();
                let id = action_id.clone();
                let expected = node.clone();
                let revision = self.fields_rev;
                let search = gpui_kit::component::button::Button::new(key)
                    .rounded(irori_ui::components::CAPSULE_RADIUS)
                    .label(t("ui.controller_hint.search"))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        let value = field.read(cx).value();
                        if !commands::valid_query(&value)
                            || revision != backend(cx).ext_host.extension_revision()
                            || commands::control(&ext, &id, cx).as_ref() != Some(&expected)
                        {
                            return;
                        }
                        let cancel = CancellationToken::new();
                        if let Some(last) = this.action_cancel.replace(cancel.clone()) {
                            last.cancel();
                        }
                        commands::dispatch(
                            ext.clone(),
                            id.clone(),
                            Some(Value::String(value.to_string())),
                            cancel,
                            w,
                            cx,
                        );
                    }));
                h_flex()
                    .gap_2()
                    .w_full()
                    .child(div().flex_1().min_w_0().child(input))
                    .child(search)
                    .into_any_element()
            }
            _ => {
                let Some(widget) = ui_slot_node_to_widget(node) else {
                    return div().into_any_element();
                };
                let namespace = format!("{}-{position}", self.ext_id);
                render_ext_slot_widget(&namespace, &widget, Some(Self::callback(cx)), cx)
            }
        }
    }
}

fn show_guide(ext: &str, node: &N, w: &mut Window, cx: &mut App) {
    let N::Guide {
        label,
        steps,
        action_id,
    } = node
    else {
        return;
    };
    let (id, expected, source) = (action_id.clone(), node.clone(), ext.to_owned());
    let index = Rc::new(std::cell::Cell::new(0usize));
    let page = index.clone();
    let steps = steps.clone();
    let len = steps.len();
    let revision = backend(cx).ext_host.extension_revision();
    open_modal_shell(
        ModalShellSpec {
            title: format!("{ext} · {label}").into(),
            width_rems: 30.,
            ..Default::default()
        },
        Rc::new(move |_, cx| {
            v_flex()
                .gap_2()
                .child(muted_xs(format!("{} / {len}", page.get() + 1), cx))
                .child(steps.get(page.get()).cloned().unwrap_or_default())
                .into_any_element()
        }),
        Some(Rc::new(move |_, cx| {
            let (id, expected, source, index) =
                (id.clone(), expected.clone(), source.clone(), index.clone());
            let last = index.get() + 1 == len;
            let cancel = CapsuleBtn::ghost("guide-cancel", t("settings.addons.action.cancel"))
                .on_press(|_, w, cx| w.close_dialog(cx));
            let next = CapsuleBtn::primary(
                "guide-next",
                if last {
                    t("settings.addons.workshop.finish")
                } else {
                    t("settings.addons.workshop.next")
                },
            )
            .on_press(move |_, w, cx| {
                if index.get() + 1 < len {
                    index.set(index.get() + 1);
                    w.refresh();
                    return;
                }
                w.close_dialog(cx);
                if revision == backend(cx).ext_host.extension_revision()
                    && commands::control(&source, &id, cx).as_ref() == Some(&expected)
                {
                    commands::dispatch(
                        source.clone(),
                        id.clone(),
                        None,
                        CancellationToken::new(),
                        w,
                        cx,
                    );
                }
            });
            modal_footer(
                None,
                vec![cancel.into_any_element(), next.into_any_element()],
                cx,
            )
        })),
        w,
        cx,
    );
}
