//! Dialog body rendering for adding a folder of PC games and ROMs.

use super::*;

impl AddFolderDialog {
    pub(super) fn render_rows(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let c = UiColors::of(cx);
        let radius = cx.theme().radius;
        let thumb_px = physical_width(rems(2.5), window);
        range
            .filter_map(|ix| {
                let row = self.rows.get(ix)?;
                let item = &row.item;
                let cover_el = row
                    .cover_url
                    .as_deref()
                    .and_then(|u| art_img(u, thumb_px, false, cx));
                let editing = self
                    .renaming
                    .as_ref()
                    .filter(|(at, _)| *at == ix)
                    .map(|(_, input)| input.clone());
                let programs: Rc<Vec<PathBuf>> = Rc::new(match item {
                    ScannedItem::Pc(game) => programs_of(game),
                    ScannedItem::Rom(_) => Vec::new(),
                });
                let detail: SharedString = if row.known {
                    t("library.folder.already_added")
                } else {
                    let program = relative(item.path(), &self.folder);
                    match item {
                        ScannedItem::Pc(game) => match game.kind {
                            FoundKind::DesktopEntry => t_args(
                                "library.folder.from_desktop_entry",
                                &[("program", &program)],
                            ),
                            FoundKind::Shortcut => {
                                t_args("library.folder.from_shortcut", &[("program", &program)])
                            }
                            FoundKind::Program | FoundKind::AppBundle => program.into(),
                        },
                        ScannedItem::Rom(_) => program.into(),
                    }
                };
                let platform: SharedString = match item {
                    ScannedItem::Pc(game) => match game.platform {
                        SideloadPlatform::Windows => "Windows".into(),
                        SideloadPlatform::Linux => "Linux".into(),
                        SideloadPlatform::Mac => "macOS".into(),
                        SideloadPlatform::Browser => "".into(),
                    },
                    ScannedItem::Rom(rom) => irori_engines::systems::get(&rom.system)
                        .map_or_else(|| rom.system.clone(), |s| s.name.clone())
                        .into(),
                };
                let current_path = item.path().to_path_buf();
                let item_install_folder = match item {
                    ScannedItem::Pc(game) => game
                        .install_folder
                        .clone()
                        .unwrap_or_else(|| self.folder.clone()),
                    ScannedItem::Rom(_) => self.folder.clone(),
                };
                let art_tip = t("library.folder.change_art");
                let thumb =
                    div()
                        .id(SharedString::from(format!("folder-art-{ix}")))
                        .w(rems(2.25))
                        .h(rems(3.0))
                        .flex_shrink_0()
                        .rounded(radius)
                        .overflow_hidden()
                        .bg(c.muted_bg)
                        .border_1()
                        .border_color(c.border)
                        .cursor_pointer()
                        .hover(move |s| s.border_color(c.primary))
                        .tooltip(move |w, cx| Tooltip::new(art_tip.clone()).build(w, cx))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_art_picker(ix, window, cx)
                        }))
                        .map(|el| match cover_el {
                            Some(img) => el.child(img.size_full().object_fit(ObjectFit::Contain)),
                            None => el
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(Icon::new(IconName::Image).small().text_color(c.muted)),
                        });
                Some(
                    h_flex()
                        .h(rems(ROW_REMS))
                        .w_full()
                        .gap_3()
                        .px_1()
                        .items_center()
                        .border_b_1()
                        .border_color(c.border)
                        .child(
                            Checkbox::new(SharedString::from(format!("folder-game-{ix}")))
                                .checked(row.picked && !row.known)
                                .disabled(row.known || self.adding)
                                .on_change(cx.listener(move |this, on: &bool, _, cx| {
                                    if let Some(row) = this.rows.get_mut(ix) {
                                        row.picked = *on;
                                        if !*on && matches!(row.item, ScannedItem::Rom(_)) {
                                            this.watch_roms = false;
                                        }
                                    }
                                    cx.notify();
                                })),
                        )
                        .child(thumb)
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(match &editing {
                                    Some(input) => Input::new(input).xsmall().into_any_element(),
                                    None => div()
                                        .text_sm()
                                        .font_medium()
                                        .truncate()
                                        .child(item.title().to_string())
                                        .into_any_element(),
                                })
                                .child(
                                    div().text_xs().text_color(c.muted).truncate().child(detail),
                                ),
                        )
                        .when(editing.is_none() && !row.known, |d| {
                            d.child(
                                icon_btn(
                                    SharedString::from(format!("folder-rename-{ix}")),
                                    IconName::Pencil,
                                    t("library.folder.rename"),
                                    cx.listener(move |this, _, w, cx| this.start_rename(ix, w, cx)),
                                )
                                .with_disabled(self.adding)
                                .with_size(Size::XSmall),
                            )
                        })
                        .when(!programs.is_empty() && !self.adding, |d| {
                            let (view, current, folder) = (
                                cx.entity().downgrade(),
                                current_path.clone(),
                                item_install_folder.clone(),
                            );
                            d.child(
                                Button::new(SharedString::from(format!("folder-program-{ix}")))
                                    .xsmall()
                                    .ghost()
                                    .icon(IconName::ChevronDown)
                                    .tooltip(t("library.folder.choose_program"))
                                    .dropdown_menu(move |mut menu, _, _| {
                                        for program in programs.iter() {
                                            let (view, program) = (view.clone(), program.clone());
                                            let label = relative(&program, &folder);
                                            let checked = program == current;
                                            menu = menu.item(
                                                PopupMenuItem::new(label)
                                                    .checked(checked)
                                                    .on_click(move |_, _, cx| {
                                                        let program = program.clone();
                                                        if let Err(err) =
                                                            view.update(cx, |this, cx| {
                                                                this.choose_program(ix, program, cx)
                                                            })
                                                        {
                                                            tracing::debug!(
                                                                "add-folder dialog closed before program pick: {err:#}"
                                                            );
                                                        }
                                                    }),
                                            );
                                        }
                                        menu
                                    }),
                            )
                        })
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_xs()
                                .text_color(c.muted)
                                .child(platform),
                        )
                        .into_any_element(),
                )
            })
            .collect()
    }
}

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
        let console_picker = self.render_console_picker(window, cx);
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
            .children(console_picker)
            .when(self.has_roms && !self.plan.is_empty(), |d| {
                d.child(self.overview(cx))
            })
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
                                cx.notify();
                            })),
                    )
                })
                .when(self.can_watch_roms, |d| {
                    d.child(
                        Checkbox::new("folder-watch-roms")
                            .label(t("library.folder.watch_roms"))
                            .checked(self.watch_roms && self.all_roms_picked())
                            .disabled(self.adding)
                            .on_change(cx.listener(|this, on: &bool, _, cx| {
                                this.set_watch_roms(*on, cx);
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
