//! Reorder providers and offer an optional refresh.
use super::*;
impl SettingsForm {
    fn move_source(&mut self, key: &str, to: usize, cx: &mut Context<Self>) {
        let b = backend(cx);
        let mut order = b.settings.app().ordered_sources();
        let Some(from) = order.iter().position(|k| *k == key) else {
            return;
        };
        if from == to || to >= order.len() {
            return;
        }
        let moved = order.remove(from);
        order.insert(to, moved);
        b.settings
            .update_app(|a| a.metadata_order = order.into_iter().map(str::to_owned).collect());
        self.media_offer = true;
        cx.notify();
    }
    pub(super) fn priority_rows(
        &self,
        fields: &[&'static FieldSpec],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let b = backend(cx);
        let app = b.settings.app();
        let order = app.ordered_sources();
        let c = UiColors::of(cx);
        let mut rows = v_flex().w_full().p_2().gap_1();
        let view = cx.entity().downgrade();
        rows = rows.child(
            h_flex()
                .px_2()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .text_sm()
                        .text_color(c.muted)
                        .child(t("settings.media.order_hint")),
                )
                .child(
                    CapsuleBtn::ghost("media-reset-order", t("settings.media.reset"))
                        .xs()
                        .off(app.metadata_order.is_empty())
                        .on_press(move |_, _, cx| {
                            backend(cx)
                                .settings
                                .update_app(|a| a.metadata_order.clear());
                            if let Err(error) = view.update(cx, |s, cx| {
                                s.media_offer = true;
                                cx.notify();
                            }) {
                                tracing::debug!(%error,"Media settings closed");
                            }
                        }),
                ),
        );
        if self.media_offer {
            let yes = cx.entity().downgrade();
            let no = yes.clone();
            rows = rows.child(
                h_flex()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .flex_wrap()
                    .child(
                        CapsuleBtn::primary("media-refresh-order", t("settings.media.refresh"))
                            .off(matches!(
                                b.artwork_fill_state(),
                                irori_services::ArtworkFillState::Running { .. }
                            ))
                            .on_press(move |_, _, cx| {
                                let b = backend(cx);
                                let ids = b
                                    .library()
                                    .games
                                    .iter()
                                    .filter(|g| !g.is_dlc)
                                    .map(|g| g.id())
                                    .collect();
                                b.start_artwork_fill(
                                    ids,
                                    irori_services::ArtworkFillKind::Metadata,
                                    false,
                                );
                                if let Err(error) = yes.update(cx, |s, cx| {
                                    s.media_offer = false;
                                    cx.notify();
                                }) {
                                    tracing::debug!(%error,"Media settings closed");
                                }
                            }),
                    )
                    .child(
                        CapsuleBtn::ghost("media-dismiss-order", t("settings.media.dismiss"))
                            .on_press(move |_, _, cx| {
                                if let Err(error) = no.update(cx, |s, cx| {
                                    s.media_offer = false;
                                    cx.notify();
                                }) {
                                    tracing::debug!(%error,"Media settings closed");
                                }
                            }),
                    ),
            );
        }
        for (i, &key) in order.iter().enumerate() {
            let mut row = h_flex()
                .id(("media-source", i))
                .w_full()
                .gap_2()
                .px_2()
                .py_1()
                .rounded_lg()
                .child(Icon::new(IconName::GripVertical).text_color(c.muted))
                .child(
                    div()
                        .text_xs()
                        .text_color(c.muted)
                        .child((i + 1).to_string()),
                );
            let content = if let Some(f) = fields
                .iter()
                .find(|f| Some(f.path) == path(key) && area(f.path) == Some(Area::Sources))
            {
                self.render_next_row(&[f], &mut 0, (false, false, false), window, cx)
            } else {
                div()
                    .py_2()
                    .child(if key == "Store" {
                        t("settings.media.store")
                    } else {
                        key.into()
                    })
                    .into_any_element()
            };
            row = row.child(div().flex_1().min_w_0().child(content));
            if let Some(target) = self.setup_target(key, cx).and_then(crate::registry::find) {
                let mut button =
                    CapsuleBtn::outline("media-configure", t("settings.media.configure")).xs();
                button.id = ("media-configure", i).into();
                row = row.child(
                    div()
                        .debug_selector(move || format!("media-configure-{key}"))
                        .child(button.on_press(cx.listener(move |_, _, _, cx| {
                            cx.emit(crate::form::JumpToField(target))
                        }))),
                );
            }
            for (up, icon, label) in [
                (true, IconName::ChevronUp, "settings.media.move_up"),
                (false, IconName::ChevronDown, "settings.media.move_down"),
            ] {
                let view = cx.entity().downgrade();
                let mut btn = CapsuleBtn::icon_only("media-shift", icon, t(label))
                    .xs()
                    .off(if up { i == 0 } else { i + 1 == order.len() });
                btn.id = (if up { "media-up" } else { "media-down" }, i).into();
                row = row.child(btn.on_press(move |_, _, cx| {
                    if let Err(error) = view.update(cx, |s, cx| {
                        s.move_source(key, if up { i.saturating_sub(1) } else { i + 1 }, cx)
                    }) {
                        tracing::debug!(%error,"Media settings closed");
                    }
                }));
            }
            rows =
                rows.child(
                    row.on_drag(DragSource(key), |d, _, _, cx| cx.new(|_| d.clone()))
                        .drag_over::<DragSource>(|style, _, _, cx| style.bg(cx.theme().drop_target))
                        .on_drop(cx.listener(move |this, d: &DragSource, _, cx| {
                            this.move_source(d.0, i, cx)
                        })),
                );
        }
        rows
    }
}
