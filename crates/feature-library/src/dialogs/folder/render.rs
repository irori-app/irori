//! Dialog body rendering for adding a folder of PC games and ROMs.

use super::*;

impl Render for AddFolderDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(picker) = &self.picker {
            return v_flex().id("folder-art-picker").child(picker.clone());
        }
        let muted = cx.theme().muted_foreground;
        let count = self.rows.len();
        let row_h = window.rem_size() * ROW_REMS;
        if self.sized_for != (count, row_h) {
            self.sizes = Rc::new(vec![size(px(0.), row_h); count]);
            self.sized_for = (count, row_h);
        }
        let picked = self.picked().len();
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
        .h(rems((count.min(7) as f32) * ROW_REMS))
        .w_full();
        let hairline = irori_ui::surface::hairline_color(cx);
        let hint_bg = cx.theme().secondary.opacity(0.4);
        let unrecognized_roms = self.unrecognized_roms;
        v_flex()
            .image_cache(self.images.clone())
            .id("folder-dialog-body")
            .gap_3()
            .child(div().text_sm().text_color(muted).child(summary))
            .when(count == 0 && unrecognized_roms > 0, |d| {
                d.child(
                    h_flex()
                        .items_start()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .rounded(rems(0.75))
                        .bg(hint_bg)
                        .border_1()
                        .border_color(hairline)
                        .text_xs()
                        .text_color(muted)
                        .child(Icon::new(IconName::Info).xsmall().mt_0p5().flex_shrink_0())
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(t("library.folder.unrecognized_roms_hint")),
                        ),
                )
            })
            .when(count > 0, |d| {
                d.child(
                    h_flex()
                        .gap_2()
                        .child(
                            Button::new("folder-all")
                                .small()
                                .ghost()
                                .label(t("library.folder.select_all"))
                                .disabled(addable == 0 || self.adding)
                                .on_click(cx.listener(|this, _, _, cx| this.set_all(true, cx))),
                        )
                        .child(
                            Button::new("folder-none")
                                .small()
                                .ghost()
                                .label(t("library.folder.select_none"))
                                .disabled(picked == 0 || self.adding)
                                .on_click(cx.listener(|this, _, _, cx| this.set_all(false, cx))),
                        ),
                )
                .child(list)
                .when(self.has_picked_pc(), |d| {
                    d.child(
                        Checkbox::new("folder-find-art")
                            .label(t("library.folder.find_art"))
                            .checked(self.find_art)
                            .disabled(self.adding)
                            .on_change(cx.listener(|this, on: &bool, _, cx| {
                                this.find_art = *on;
                                cx.notify();
                            })),
                    )
                })
                .when(self.can_watch_roms, |d| {
                    d.child(
                        Checkbox::new("folder-watch-roms")
                            .label(t("library.folder.watch_roms"))
                            .checked(self.watch_roms)
                            .disabled(self.adding)
                            .on_change(cx.listener(|this, on: &bool, _, cx| {
                                this.watch_roms = *on;
                                cx.notify();
                            })),
                    )
                })
                .child(
                    h_flex()
                        .gap_2()
                        .text_xs()
                        .text_color(muted)
                        .child(Icon::new(IconName::Info).xsmall())
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(t("library.folder.skipped_hint")),
                        ),
                )
            })
            .child(
                DialogFooter::new()
                    .child(
                        Button::new("folder-cancel")
                            .ghost()
                            .rounded_full()
                            .label(t("library.common.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .when(count == 0, |footer| {
                        footer.child(
                            Button::new("folder-add-single")
                                .primary()
                                .rounded_full()
                                .icon(IconName::Plus)
                                .label(t("library.folder.add_single"))
                                .on_click(|_, window, cx| {
                                    window.close_dialog(cx);
                                    crate::dialogs::sideload::open_add_game_dialog(window, cx);
                                }),
                        )
                    })
                    .when(count > 0, |footer| {
                        footer.child(
                            Button::new("folder-add")
                                .primary()
                                .rounded_full()
                                .icon(IconName::Plus)
                                .label(match picked {
                                    1 => t("library.folder.add_one"),
                                    n => t_args(
                                        "library.folder.add_other",
                                        &[("count", &n.to_string())],
                                    ),
                                })
                                .loading(self.adding)
                                .disabled(picked == 0 || self.adding)
                                .on_click(cx.listener(|this, _, window, cx| this.add(window, cx))),
                        )
                    }),
            )
    }
}
