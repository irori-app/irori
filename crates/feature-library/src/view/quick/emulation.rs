//! Console filters and setup status for the emulated library.
use super::*;
use gpui_kit::{StyledImage as _, component::v_flex};
impl LibraryView {
    /// Inline console filter strip shown while viewing the `Emulated` tab:
    /// `All systems` plus one pill per console currently in the library,
    /// paired with a direct `+ Add folder` shortcut.
    pub(in crate::view) fn render_emulated_systems_bar(
        &mut self,
        filter: &ViewFilter,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if filter.store != irori_services::StoreFilter::Store(irori_core::Runner::Emulation) {
            self.rom_setup = RomSetup::default();
            return None;
        }
        let present = {
            let lib = models(cx).library.read(cx);
            crate::filter::present_systems(&lib.snapshot)
        };
        let c = UiColors::of(cx);
        let active_fg = legible(c.primary, &[c.bg], TEXT_CONTRAST, cx);
        let idle_bg = c.secondary.opacity(0.42);
        let all_selected = filter.systems.is_empty();

        let make_chip = |id: SharedString, label: SharedString, selected: bool| {
            h_flex()
                .id(id.clone())
                .debug_selector(move || id.to_string())
                .keyboard_focusable(cx)
                .flex_shrink_0()
                .h(rems(1.6))
                .px_2p5()
                .items_center()
                .rounded_full()
                .border_1()
                .cursor_pointer()
                .text_xs()
                .map(|el| {
                    if selected {
                        el.bg(c.primary.opacity(0.16))
                            .border_color(c.primary.opacity(0.65))
                            .text_color(active_fg)
                            .font_semibold()
                    } else {
                        let hover_bg = irori_ui::surface::hover_wash(cx);
                        el.bg(idle_bg)
                            .border_color(c.hairline)
                            .text_color(c.muted)
                            .font_medium()
                            .hover(move |s| s.bg(hover_bg).text_color(c.fg))
                    }
                })
                .child(label)
        };

        let all_chip = make_chip(
            "emulated-sys-all".into(),
            t("library.emulated.all_systems"),
            all_selected,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.update_filter(|f| f.systems.clear(), cx);
        }));

        let empty = present.is_empty();
        self.check_roms(&present, cx);
        let pending = self.rom_setup.pending.clone();
        let pending_chip = (!pending.is_empty()).then(|| {
            let count = models(cx)
                .library
                .read(cx)
                .snapshot
                .games
                .iter()
                .filter(|g| g.system.as_ref().is_some_and(|id| pending.contains(id)))
                .count();
            make_chip(
                "emulated-pending".into(),
                format!("{} · {count}", t("library.emulated.pending")).into(),
                filter.systems == pending,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.update_filter(
                    |f| {
                        if f.systems == pending {
                            f.systems.clear()
                        } else {
                            f.systems = pending.clone()
                        }
                    },
                    cx,
                );
            }))
        });
        let system_chips = present.into_iter().map(|sys_id| {
            let selected = filter.systems.len() == 1 && filter.systems.contains(&sys_id);
            let label: SharedString = irori_engines::systems::get(&sys_id)
                .map_or_else(|| sys_id.clone(), |s| s.short.clone())
                .into();
            let toggle_id = sys_id.clone();
            make_chip(
                SharedString::from(format!("emulated-sys-{sys_id}")),
                label,
                selected,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                let id = toggle_id.clone();
                this.update_filter(
                    move |f| {
                        if f.systems.len() == 1 && f.systems.contains(&id) {
                            f.systems.clear();
                        } else {
                            f.systems.clear();
                            f.systems.insert(id);
                        }
                    },
                    cx,
                );
            }))
        });

        let box_art_button = crate::emulation_store(cx).and_then(|store| {
            use irori_ui::store_ports::emulation::LaunchBoxStatus;
            match store.launchbox_status() {
                LaunchBoxStatus::Ready => None,
                status => {
                    let downloading = status == LaunchBoxStatus::Downloading;
                    Some(
                        Button::new("library-emulated-get-box-art")
                            .debug_selector(|| "library-emulated-get-box-art".into())
                            .xsmall()
                            .outline()
                            .rounded_full()
                            .icon(IconName::Image)
                            .loading(downloading)
                            .disabled(downloading)
                            .label(if downloading {
                                t("library.emulated.getting_box_art")
                            } else {
                                t("library.emulated.get_box_art")
                            })
                            .tooltip(t("library.emulated.get_box_art_tooltip"))
                            .on_click(|_, window, cx| crate::launchbox::start_download(window, cx)),
                    )
                }
            }
        });

        let banner = self.rom_banner(empty, filter, cx);
        Some(
            v_flex()
                .id("library-emulated-systems-bar")
                .debug_selector(|| "library-emulated-systems-bar".into())
                .w_full()
                .gap_2()
                .child(banner)
                .when(!empty, |col| {
                    col.child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .flex_wrap()
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .items_center()
                                    .flex_wrap()
                                    .gap_1p5()
                                    .child(all_chip)
                                    .children(pending_chip)
                                    .children(system_chips),
                            )
                            .children(box_art_button),
                    )
                })
                .into_any_element(),
        )
    }
    fn check_roms(&mut self, present: &[String], cx: &mut Context<Self>) {
        let empty = present.is_empty();
        if !empty
            && (present != self.rom_setup.platforms.as_slice()
                || self
                    .rom_setup
                    .checked
                    .is_none_or(|last| last.elapsed().as_secs() >= 60))
        {
            let b = irori_ui::backend(cx);
            self.rom_setup.platforms = present.to_vec();
            let stamp = std::time::Instant::now();
            self.rom_setup.checked = Some(stamp);
            let ids = present.to_vec();
            let task = irori_ui::run(cx, async move {
                let (bios, engines) = futures::join!(b.bios_statuses(), b.engine_statuses());
                use irori_engines::bios::SystemState;
                Ok(ids
                    .into_iter()
                    .filter(|id| {
                        bios.iter().any(|s| {
                            s.system == *id
                                && matches!(
                                    s.state,
                                    SystemState::Missing | SystemState::Unrecognized
                                )
                        }) || !b.system_engine(id, &engines).is_some_and(|choice| {
                            engines
                                .iter()
                                .any(|s| s.manifest.id == choice.engine && s.plays(&choice))
                        })
                    })
                    .collect::<std::collections::BTreeSet<_>>())
            });
            cx.spawn(async move |this, cx| {
                if let Ok(pending) = task.await {
                    if this
                        .update(cx, |this, cx| {
                            if this.rom_setup.checked == Some(stamp) {
                                this.rom_setup.pending = pending;
                                cx.notify();
                            }
                        })
                        .is_err()
                    {
                        tracing::debug!("library closed during ROM setup check");
                    }
                }
            })
            .detach();
        }
    }
    fn rom_banner(
        &self,
        empty: bool,
        filter: &ViewFilter,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let c = UiColors::of(cx);
        use gpui_kit::{Image, ImageFormat, img, linear_color_stop, linear_gradient};
        static SUNSET: std::sync::OnceLock<Arc<Image>> = std::sync::OnceLock::new();
        let system =
            (filter.systems.len() == 1).then(|| filter.systems.iter().next().unwrap().clone());
        let single = system.clone().unwrap_or_default();
        let label = if empty {
            t("library.emulated.welcome")
        } else {
            format!(
                "{} · {}",
                t("library.chips.emulated"),
                self.frame
                    .chip_counts
                    .preset(PresetChip::Emulated)
                    .unwrap_or(0)
            )
            .into()
        };
        h_flex()
            .relative()
            .w_full()
            .overflow_hidden()
            .rounded(rems(0.9))
            .bg(c.secondary)
            .child(
                div()
                    .absolute()
                    .right_0()
                    .top_0()
                    .bottom_0()
                    .w(gpui_kit::relative(0.52))
                    .max_w(rems(if empty { 24. } else { 18. }))
                    .overflow_hidden()
                    .child(
                        img(SUNSET
                            .get_or_init(|| {
                                Arc::new(Image::from_bytes(
                                    ImageFormat::Svg,
                                    include_bytes!("../sunset.svg").to_vec(),
                                ))
                            })
                            .clone())
                        .size_full()
                        .object_fit(gpui_kit::ObjectFit::Cover),
                    )
                    .child(div().absolute().inset_0().bg(linear_gradient(
                        90.,
                        linear_color_stop(c.secondary, 0.),
                        linear_color_stop(c.secondary.opacity(0.), 0.65),
                    ))),
            )
            .child(
                v_flex()
                    .relative()
                    .gap_2()
                    .p_3()
                    .pl_4()
                    .child(div().font_semibold().child(label))
                    .when(empty, |col| {
                        col.child(
                            div()
                                .text_sm()
                                .text_color(c.muted)
                                .child(t("library.sideload.rom_file_hint")),
                        )
                    })
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_wrap()
                            .child(
                                Button::new("library-emulated-add-folder")
                                    .small()
                                    .primary()
                                    .rounded_full()
                                    .icon(IconName::FolderPlus)
                                    .label(t("library.emulated.add_folder"))
                                    .on_click(move |_, window, cx| {
                                        crate::open_platform_folder(system.clone(), window, cx)
                                    }),
                            )
                            .child(
                                Button::new("library-emulated-add-file")
                                    .small()
                                    .outline()
                                    .rounded_full()
                                    .label(t("library.folder.add_single"))
                                    .on_click(move |_, window, cx| {
                                        irori_ui::hooks::open_add_emulated_game(
                                            single.clone(),
                                            window,
                                            cx,
                                        )
                                    }),
                            )
                            .child(
                                Button::new("library-emulated-setup")
                                    .small()
                                    .outline()
                                    .rounded_full()
                                    .icon(IconName::Settings)
                                    .tooltip(t("library.empty.set_up_emulation"))
                                    .when(!self.rom_setup.pending.is_empty(), |b| {
                                        b.label(t("library.empty.set_up_emulation"))
                                    })
                                    .on_click(|_, _, cx| {
                                        irori_ui::navigate(irori_ui::Route::Emulators, cx)
                                    }),
                            ),
                    ),
            )
    }
}
