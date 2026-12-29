//! Reorder every provider, including unconfigured ones, without starting a fetch.
use super::*;
use gpui_kit::FocusHandle;
use irori_core::settings::METADATA_SOURCES;
use irori_services::{ArtworkFillKind, ArtworkFillState};
use irori_ui::components::{Pill, SettingRow};

type DragSource = irori_ui::components::DraggedItem<MediaPage>;

fn heading(title: SharedString, hint: SharedString, cx: &Context<SettingsForm>) -> Div {
    v_flex()
        .flex_1()
        .min_w(rems(11.))
        .gap_1()
        .child(div().text_sm().font_semibold().child(title))
        .child(irori_ui::components::layout::muted_xs(hint, cx))
}

fn source_name(key: &'static str) -> SharedString {
    match key {
        "Store" => t("settings.media.store"),
        "Wikipedia" => t("settings.field.wikipedia.label"),
        _ => key.into(),
    }
}

fn moved_order(mut order: Vec<&'static str>, key: &str, to: usize) -> Option<Vec<&'static str>> {
    let from = order.iter().position(|source| *source == key)?;
    if from == to || to >= order.len() {
        return None;
    }
    let source = order.remove(from);
    order.insert(to, source);
    Some(order)
}

fn summary(active: &[&'static str]) -> SharedString {
    let mut text = active
        .iter()
        .take(4)
        .map(|name| source_name(name).to_string())
        .collect::<Vec<_>>()
        .join(" › ");
    if active.len() > 4 {
        text.push_str(&format!(" +{}", active.len() - 4));
    }
    text.into()
}

impl SettingsForm {
    fn source_active(&self, key: &str, cx: &Context<Self>) -> bool {
        if let Some(provider) = Provider::ALL.into_iter().find(|p| p.name() == key) {
            return self.provider_state(provider, cx).active;
        }
        source_path(key).is_none_or(|path| self.bool_value(path))
    }

    fn move_source(&mut self, key: &str, to: usize, cx: &mut Context<Self>) {
        let order = backend(cx).settings.app().ordered_sources();
        if let Some(order) = moved_order(order, key, to)
            && let Some(&moved) = order.get(to)
        {
            self.save_order(order, moved, cx);
        }
    }

    fn save_order(
        &mut self,
        order: Vec<&'static str>,
        reveal: &'static str,
        cx: &mut Context<Self>,
    ) {
        if self.media.saving {
            return;
        }
        let b = backend(cx);
        // An empty preference restores the normal metadata pipeline, including
        // when the user returns to the default order by hand.
        let stored = if order == METADATA_SOURCES {
            Vec::new()
        } else {
            order.into_iter().map(str::to_owned).collect()
        };
        self.media.saving = true;
        self.media.offer = false;
        cx.notify();
        let task = irori_ui::state::run_infallible(cx, async move {
            b.settings
                .update_app(move |app| app.metadata_order = stored);
        });
        cx.spawn(async move |this, cx| {
            let saved = task.await.is_some();
            if let Err(error) = this.update(cx, |this, cx| {
                this.media.saving = false;
                this.media.offer = saved;
                this.media.position.reveal.set(Some(reveal));
                cx.notify();
            }) {
                tracing::debug!(%error, "Media settings closed");
            }
        })
        .detach();
    }

    fn order_offer(&self, focus: &FocusHandle, cx: &mut Context<Self>) -> Div {
        let b = backend(cx);
        let running = matches!(b.artwork_fill_state(), ArtworkFillState::Running { .. });
        let disabled = running || !b.is_online() || !b.library().games.iter().any(|g| !g.is_dlc);
        let no = focus.clone();
        let yes = focus.clone();
        let c = UiColors::of(cx);
        h_flex()
            .w_full()
            .flex_wrap()
            .px_4()
            .py_3()
            .gap_2()
            .items_center()
            .debug_selector(|| "media-order-offer".into())
            .bg(c.primary.opacity(0.055))
            .child(
                heading(
                    t("settings.media.saved"),
                    t("settings.media.refresh_prompt"),
                    cx,
                )
                .when(!b.is_online(), |line| {
                    line.child(
                        div()
                            .text_xs()
                            .text_color(c.muted)
                            .child(t("settings.media.wait_online")),
                    )
                }),
            )
            .child(
                CapsuleBtn::ghost("media-dismiss-order", t("settings.media.dismiss"))
                    .debug("media-dismiss-order")
                    .on_press(cx.listener(move |this, _, window, cx| {
                        this.media.offer = false;
                        this.media.position.reveal.set(Some("media-sources"));
                        no.focus(window, cx);
                        cx.notify();
                    })),
            )
            .child(
                CapsuleBtn::primary("media-refresh-order", t("settings.media.refresh"))
                    .btn_icon(IconName::RefreshCw)
                    .debug("media-refresh-order")
                    .off(disabled)
                    .on_press(cx.listener(move |this, _, window, cx| {
                        let b = backend(cx);
                        if !b.is_online()
                            || matches!(b.artwork_fill_state(), ArtworkFillState::Running { .. })
                        {
                            return;
                        }
                        let ids = b
                            .library()
                            .games
                            .iter()
                            .filter(|g| !g.is_dlc)
                            .map(|g| g.id())
                            .collect::<Vec<_>>();
                        if !ids.is_empty() {
                            b.queue_scores(irori_services::ScoreRequest::Automatic);
                            b.start_artwork_fill(ids, ArtworkFillKind::Metadata, false);
                            this.media.offer = false;
                            this.media.position.reveal.set(Some("media-sources"));
                            yes.focus(window, cx);
                            cx.notify();
                        }
                    })),
            )
    }

    fn source_row(
        &self,
        key: &'static str,
        index: usize,
        fields: &[&'static FieldSpec],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let c = UiColors::of(cx);
        let name = source_name(key);
        let hint = t("settings.media.reorder_keys");
        let grip = h_flex()
            .id(SharedString::from(format!("media-grip-{key}")))
            .debug_selector(move || format!("media-grip-{key}"))
            .role(gpui_kit::Role::ListItem)
            .aria_label(name.clone())
            .aria_description(hint.clone())
            .aria_position_in_set(index + 1)
            .aria_size_of_set(METADATA_SOURCES.len())
            .keyboard_focusable(cx)
            .cursor_grab()
            .tooltip(move |w, cx| irori_ui::tooltip::plain(hint.clone(), w, cx))
            .on_key_down(
                cx.listener(move |this, ev: &gpui_kit::KeyDownEvent, _, cx| {
                    if ev.keystroke.modifiers != gpui_kit::Modifiers::none() {
                        return;
                    }
                    let to = match ev.keystroke.key.as_str() {
                        "up" => index.saturating_sub(1),
                        "down" => index + 1,
                        _ => return,
                    };
                    cx.stop_propagation();
                    this.move_source(key, to, cx);
                }),
            )
            .flex_shrink_0()
            .gap_2()
            .py_1()
            .text_color(c.muted)
            .child(Icon::new(IconName::GripVertical).small())
            .child(
                div()
                    .text_xs()
                    .font_family(irori_ui::theme::MONO_FONT_FAMILY)
                    .child(format!("{:02}", index + 1)),
            );
        // Share the same label inset for switches, links and built-in sources.
        let body = if let Some(field) = fields.iter().find(|f| Some(f.path) == source_path(key)) {
            self.render_field(field, false, window, cx)
        } else {
            let control =
                if let Some(provider) = Provider::ALL.into_iter().find(|p| p.name() == key) {
                    let label = if self.provider_state(provider, cx).active {
                        t("settings.game_defaults.wine.manage")
                    } else {
                        t("settings.media.configure")
                    };
                    let mut button = CapsuleBtn::ghost("media-configure", label)
                        .debug(format!("media-configure-{key}"))
                        .xs();
                    button.id = SharedString::from(format!("media-configure-{key}")).into();
                    button
                        .on_press(cx.listener(move |this, _, _, cx| {
                            this.media.reveal(provider.field());
                            cx.notify();
                        }))
                        .into_any_element()
                } else {
                    div().into_any_element()
                };
            SettingRow::new(name.clone(), control).into_any_element()
        };
        let row = h_flex()
            .id(SharedString::from(format!("media-source-{key}")))
            .debug_selector(move || format!("media-source-{key}"))
            .w_full()
            .pl_3()
            .min_h(rems(2.85))
            .items_center()
            .child(grip)
            .child(div().flex_1().min_w_0().child(body))
            .on_drag(DragSource::new(key, name), |d, _, _, cx| {
                cx.new(|_| d.clone())
            })
            .drag_over::<DragSource>(|style, _, _, cx| style.bg(cx.theme().drop_target))
            .on_drop(
                cx.listener(move |this, d: &DragSource, _, cx| this.move_source(&d.id, index, cx)),
            );
        self.media.position.target(
            source_path(key)
                .filter(|p| self.media.position.reveal.get() == Some(*p))
                .unwrap_or(key),
            row,
        )
    }

    pub(super) fn priority_rows(
        &self,
        fields: &[&'static FieldSpec],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let order = backend(cx).settings.app().ordered_sources();
        let active = order
            .iter()
            .copied()
            .filter(|key| self.source_active(key, cx))
            .collect::<Vec<_>>();
        let c = UiColors::of(cx);
        let open = self.media.priority;
        let focus = window
            .use_keyed_state("media-priority-focus", cx, |_, cx| {
                cx.focus_handle().tab_stop(true)
            })
            .read(cx)
            .clone();
        let head = focus.clone();
        let label = t("settings.media.sources");
        let description = summary(&active);
        let header = h_flex()
            .id("media-sources")
            .debug_selector(|| "media-sources".into())
            .role(gpui_kit::Role::Button)
            .aria_label(label.clone())
            .aria_description(description.clone())
            .aria_expanded(open)
            .w_full()
            .min_w_0()
            .items_center()
            .gap_2()
            .px_4()
            .py_3()
            .track_focus(&focus)
            .keyboard_focusable(cx)
            .rounded(rems(0.8))
            .bg(c.secondary)
            .cursor_pointer()
            .hover(move |d| d.bg(c.secondary.blend(c.primary.opacity(0.055))))
            .child(icon_halo(IconName::Layers, c.primary, rems(1.95), cx).rounded(rems(0.65)))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(div().text_sm().font_semibold().child(label))
                    .child(div().text_xs().text_color(c.muted).child(description)),
            )
            .child(Pill::neutral(t_args(
                "settings.media.active",
                &[("count", &active.len().to_string())],
            )))
            .child(
                Icon::new(if open {
                    IconName::ChevronUp
                } else {
                    IconName::ChevronDown
                })
                .small(),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.media.priority = !this.media.priority;
                this.media.position.reveal.set(Some("media-sources"));
                head.focus(window, cx);
                cx.notify();
            }));
        let mut rows = v_flex()
            .w_full()
            .min_w_0()
            .rounded(rems(0.9))
            .border_1()
            .border_color(c.hairline)
            .bg(c.secondary)
            .child(self.media.position.target("media-sources", header));
        if !open {
            return rows;
        }
        let reset_focus = focus.clone();
        rows = rows.child(hairline(cx)).child(
            h_flex()
                .w_full()
                .items_center()
                .flex_wrap()
                .px_4()
                .py_3()
                .gap_2()
                .child(heading(
                    t("settings.media.order"),
                    t("settings.media.order_hint"),
                    cx,
                ))
                .child(
                    CapsuleBtn::outline("media-reset-order", t("settings.media.reset"))
                        .debug("media-reset-order")
                        .btn_icon(IconName::RotateCcw)
                        .off(self.media.saving || order == METADATA_SOURCES)
                        .on_press(cx.listener(move |this, _, window, cx| {
                            this.save_order(METADATA_SOURCES.to_vec(), "media-sources", cx);
                            reset_focus.focus(window, cx);
                        })),
                ),
        );
        if self.media.offer {
            rows = rows.child(hairline(cx)).child(self.order_offer(&focus, cx));
        }
        for (index, &key) in order.iter().enumerate() {
            rows = rows
                .child(hairline(cx))
                .child(self.source_row(key, index, fields, window, cx));
        }
        for &field in fields
            .iter()
            .filter(|f| matches!(f.path, "iroriSteamTitleMatch" | "iroriSteamTagLimit"))
        {
            let row = self.render_field(field, false, window, cx);
            rows = rows
                .child(hairline(cx))
                .child(self.media.position.target(field.path, row));
        }
        rows
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
