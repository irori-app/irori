//! Dialog body rendering for adding a folder of PC games and ROMs.

use super::*;

impl Render for AddFolderDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(picker) = &self.picker {
            return v_flex().id("folder-art-picker").child(picker.clone());
        }
        let (c, count) = (UiColors::of(cx), self.rows.len());
        let row_h = window.rem_size() * ROW_REMS;
        if self.sized_for != (count, row_h) {
            self.sizes = Rc::new(vec![size(px(0.), row_h); count]);
            self.sized_for = (count, row_h);
        }
        let picked = self.rows.iter().filter(|r| r.picked && !r.known).count();
        let has_picked_rom = self
            .rows
            .iter()
            .any(|r| r.picked && !r.known && matches!(r.item, ScannedItem::Rom(_)));
        let videos = has_picked_rom && self.scrape;
        let addable = self.rows.iter().filter(|r| !r.known).count();
        let folder = self.folder.display().to_string();
        let summary = match count {
            0 => t_args("library.folder.none_found", &[("folder", &folder)]),
            1 => t_args("library.folder.found_one", &[("folder", &folder)]),
            n => t_args(
                "library.folder.found_other",
                &[("count", &n.to_string()), ("folder", &folder)],
            ),
        };
        let list = v_virtual_list(
            cx.entity(),
            "folder-games",
            self.sizes.clone(),
            |this, range, window, cx| this.render_rows(range, window, cx),
        )
        .h(rems(
            (count.min(if self.has_roms { 3 } else { 7 }) as f32) * ROW_REMS,
        ))
        .w_full();
        let primary_action = self.primary_action(count, picked, addable, cx);
        v_flex()
            .image_cache(self.images.clone())
            .id("folder-dialog-body")
            .gap_3()
            .child(muted_sm(summary, cx))
            .when(addable < count, |d| {
                d.child(muted_sm(
                    format!(
                        "{} · {}",
                        t("library.folder.already_added"),
                        count - addable
                    )
                    .into(),
                    cx,
                ))
            })
            .when(self.unrecognized_roms > 0, |d| {
                d.child(
                    h_flex()
                        .items_start()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .rounded(rems(0.75))
                        .bg(c.secondary.opacity(0.4))
                        .border_1()
                        .border_color(c.hairline)
                        .text_xs()
                        .text_color(c.muted)
                        .child(Icon::new(IconName::Info).xsmall().mt_0p5().flex_shrink_0())
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(t("library.folder.unrecognized_roms_hint")),
                        ),
                )
            })
            .when(self.has_roms, |d| d.child(self.overview(cx)))
            .when(count > 0, |d| {
                d.when(self.expanded, |d| {
                    d.child(
                        h_flex()
                            .gap_2()
                            .child(
                                ghost_btn(
                                    "folder-all",
                                    t("library.folder.select_all"),
                                    cx.listener(|this, _, _, cx| this.set_all(true, cx)),
                                )
                                .with_disabled(addable == 0 || self.adding),
                            )
                            .child(
                                ghost_btn(
                                    "folder-none",
                                    t("library.folder.select_none"),
                                    cx.listener(|this, _, _, cx| this.set_all(false, cx)),
                                )
                                .with_disabled(picked == 0 || self.adding),
                            ),
                    )
                    .child(list)
                })
                .when(picked > 0, |d| {
                    d.child(
                        Checkbox::new("folder-find-art")
                            .label(if self.has_roms {
                                t("library.folder.fetch_media")
                            } else {
                                t("library.folder.find_art")
                            })
                            .checked(self.find_art)
                            .disabled(self.adding)
                            .on_change(cx.listener(|this, on: &bool, _, cx| {
                                this.find_art = *on;
                                cx.notify();
                            })),
                    )
                })
                .when(videos, |d| {
                    d.child(
                        Checkbox::new("folder-videos")
                            .label(t("library.scrape.videos"))
                            .checked(self.find_art && self.videos)
                            .disabled(self.adding || !self.find_art)
                            .on_change(cx.listener(|this, on: &bool, _, cx| {
                                this.videos = *on;
                                cx.notify()
                            })),
                    )
                })
                .when(self.can_watch_roms, |d| {
                    d.child(
                        Checkbox::new("folder-watch-roms")
                            .label(t("library.folder.watch_roms"))
                            .checked(self.watch_roms && self.all_roms_picked())
                            .disabled(self.adding || !self.all_roms_picked())
                            .on_change(cx.listener(|this, on: &bool, _, cx| {
                                this.watch_roms = *on;
                                cx.notify();
                            })),
                    )
                })
                .when(self.offer_launchbox && has_picked_rom, |d| {
                    d.child(
                        h_flex().child(
                            div()
                                .debug_selector(|| "folder-download-launchbox".into())
                                .child(
                                    Checkbox::new("folder-download-launchbox")
                                        .label(t("library.folder.download_launchbox"))
                                        .checked(self.download_launchbox)
                                        .disabled(self.adding || !self.find_art)
                                        .on_change(cx.listener(|this, on: &bool, _, cx| {
                                            this.download_launchbox = *on;
                                            cx.notify();
                                        })),
                                ),
                        ),
                    )
                })
                .when(
                    self.rows
                        .iter()
                        .any(|row| matches!(row.item, ScannedItem::Pc(_))),
                    |d| {
                        d.child(
                            h_flex()
                                .gap_2()
                                .text_xs()
                                .text_color(c.muted)
                                .child(Icon::new(IconName::Info).xsmall())
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(t("library.folder.skipped_hint")),
                                ),
                        )
                    },
                )
            })
            .child(modal_footer(
                None,
                vec![
                    close_modal_button("folder-cancel", t("library.common.cancel")),
                    primary_action,
                ],
                cx,
            ))
    }
}

impl AddFolderDialog {
    fn primary_action(
        &self,
        count: usize,
        picked: usize,
        addable: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if count == 0 {
            primary_btn(
                "folder-add-single",
                t("library.folder.add_single"),
                |_, w, cx| {
                    w.close_dialog(cx);
                    irori_ui::import_dialogs::open_add_game_dialog(w, cx);
                },
            )
            .with_icon(IconName::Plus)
            .into_any_element()
        } else {
            let label = if addable == 0 && self.can_watch_roms {
                t("library.common.save")
            } else if picked == 1 {
                t("library.folder.add_one")
            } else {
                t_args(
                    "library.folder.add_other",
                    &[("count", &picked.to_string())],
                )
            };
            primary_btn(
                "folder-add",
                label,
                cx.listener(|this, _, w, cx| this.add(w, cx)),
            )
            .with_icon(IconName::Plus)
            .with_disabled(
                (picked == 0 && !(addable == 0 && self.can_watch_roms && self.watch_roms))
                    || self.adding,
            )
            .with_loading(self.adding)
            .into_any_element()
        }
    }
}
