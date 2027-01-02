//! Rendering for [`SaveBackupsPanel`] across both the standalone Game Page
//! sheet and the embedded `Game Settings -> Saves` card layout.

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _, StyledExt as _,
    WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, div, px, rems,
};
use irori_services_backups::ludusavi::{can_install, is_install_cancelled};
use irori_services_backups::{GameBackups, LudusaviInfo};

use irori_ui::i18n::{t, t_args};
use irori_ui::state::backend;
use irori_ui::style::{ICON_CONTRAST, KeyboardFocusable as _, legible};
use irori_ui::surface::{hairline_color, hairline_strong};
use irori_ui::tooltip::plain as plain_tooltip;

use super::{Load, SaveBackupsPanel, choose_program, open_folder, open_install_page};

pub(super) const CAPSULE_RADIUS: Pixels = px(999.);

pub(crate) fn report_install(
    result: &anyhow::Result<LudusaviInfo>,
    window: &mut Window,
    cx: &mut App,
) {
    match result {
        Ok(info) => {
            let msg = match &info.version {
                Some(v) => t_args("ui.backups.installed_version", &[("version", v)]),
                None => t("ui.backups.installed"),
            };
            window.push_notification(Notification::success(msg), cx);
        }
        Err(e) if !is_install_cancelled(e) => {
            window.push_notification(
                Notification::error(format!("{e:#}")).title(t("ui.backups.install_failed")),
                cx,
            );
        }
        Err(_) => {}
    }
}

/// Ludusavi isn't installed: compact status + 1-click install / locate actions.
pub(super) fn render_missing(
    installing: bool,
    on_install: impl Fn(&mut Window, &mut App) + 'static,
    on_found: impl Fn(&mut Window, &mut App) + Clone + 'static,
    cx: &App,
) -> AnyElement {
    let retry = on_found.clone();
    let offer_install = can_install();
    let desc_key = if offer_install {
        "ui.backups.missing_description_install"
    } else {
        "ui.backups.missing_description"
    };
    let cap_btn = |id: &'static str, icon, key| {
        Button::new(id)
            .small()
            .rounded(CAPSULE_RADIUS)
            .icon(icon)
            .label(t(key))
    };
    let primary_btn = if offer_install {
        let key = if installing {
            "ui.backups.installing"
        } else {
            "ui.backups.install_ludusavi"
        };
        cap_btn("ludusavi-install", IconName::Download, key)
            .primary()
            .loading(installing)
            .disabled(installing)
            .on_click(move |_, window, cx| on_install(window, cx))
    } else {
        cap_btn(
            "ludusavi-get",
            IconName::ExternalLink,
            "ui.backups.get_ludusavi",
        )
        .primary()
        .on_click(|_, window, cx| open_install_page(window, cx))
    };
    let buttons = h_flex()
        .gap_2()
        .flex_wrap()
        .items_center()
        .child(primary_btn)
        .child(
            cap_btn(
                "ludusavi-choose",
                IconName::FolderOpen,
                "ui.backups.choose_program",
            )
            .outline()
            .disabled(installing)
            .on_click(move |_, window, cx| choose_program(window, cx, on_found.clone())),
        )
        .child(
            Button::new("ludusavi-retry")
                .ghost()
                .small()
                .rounded(px(999.))
                .icon(IconName::RefreshCw)
                .tooltip(t("ui.backups.check_again"))
                .accessibility_label(t("ui.backups.check_again"))
                .disabled(installing)
                .on_click(move |_, window, cx| retry(window, cx)),
        );
    let tip: SharedString = format!("{}\n{}", t(desc_key), t("ui.backups.missing_help")).into();
    v_flex()
        .gap_2p5()
        .child(info_tip_cluster(
            "ludusavi-missing",
            t("ui.backups.missing_title"),
            tip,
            false,
            cx,
        ))
        .child(buttons)
        .into_any_element()
}

pub(super) fn info_tip_cluster(
    id_prefix: &'static str,
    label: SharedString,
    tip: SharedString,
    text_xs: bool,
    cx: &App,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let hover_tip = tip.clone();
    let label_el = if text_xs {
        div()
            .min_w_0()
            .text_xs()
            .font_medium()
            .text_color(muted)
            .child(label)
    } else {
        div().min_w_0().text_sm().font_medium().child(label)
    };
    h_flex()
        .id(gpui_kit::ElementId::Name(
            format!("{id_prefix}-tip-cluster").into(),
        ))
        .min_w_0()
        .gap_1()
        .items_center()
        .tooltip(move |window, cx| plain_tooltip(hover_tip.clone(), window, cx))
        .child(label_el)
        .child(
            Button::new(gpui_kit::ElementId::Name(
                format!("{id_prefix}-tip-icon").into(),
            ))
            .ghost()
            .xsmall()
            .compact()
            .rounded(CAPSULE_RADIUS)
            .flex_shrink_0()
            .icon(IconName::Info)
            .text_color(muted)
            .accessibility_label(tip),
        )
        .into_any_element()
}

pub(super) fn neutral_capsule_tag(label: SharedString, cx: &App) -> Tag {
    let theme = cx.theme();
    Tag::custom(theme.background, theme.muted_foreground, hairline_color(cx))
        .xsmall()
        .rounded_full()
        .flex_shrink_0()
        .whitespace_nowrap()
        .child(label)
}

impl SaveBackupsPanel {
    /// Render Ludusavi status, title match, primary backup/locate actions, and
    /// the expandable tonal title picker (without the backup history list).
    pub fn render_summary(&self, panel: Entity<Self>, cx: &App) -> AnyElement {
        let pad_x = if self.embedded { rems(1.0) } else { rems(0.0) };
        let pad_y = if self.embedded {
            rems(0.85)
        } else {
            rems(0.25)
        };
        match &self.load {
            Load::Loading => div()
                .px(pad_x)
                .py(pad_y)
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(t("ui.backups.loading"))
                .into_any_element(),
            Load::Missing => {
                let weak = panel.downgrade();
                let install_weak = weak.clone();
                div()
                    .px(pad_x)
                    .py(pad_y)
                    .child(render_missing(
                        self.installing,
                        move |window, cx| {
                            if let Some(p) = install_weak.upgrade() {
                                p.update(cx, |this, cx| this.install(window, cx));
                            }
                        },
                        move |window, cx| {
                            if let Some(p) = weak.upgrade() {
                                p.update(cx, |this, cx| {
                                    this.load = Load::Loading;
                                    this.reload(window, cx);
                                    cx.notify();
                                });
                            }
                        },
                        cx,
                    ))
                    .into_any_element()
            }
            Load::Failed(error) => {
                let p = panel.clone();
                v_flex()
                    .px(pad_x)
                    .py(pad_y)
                    .gap_2()
                    .child(
                        Alert::error("ludusavi-failed", error.clone())
                            .title(t("ui.backups.load_failed")),
                    )
                    .child(
                        h_flex().child(
                            Button::new("ludusavi-reload")
                                .outline()
                                .small()
                                .rounded(CAPSULE_RADIUS)
                                .icon(IconName::RefreshCw)
                                .label(t("ui.backups.check_again"))
                                .on_click(move |_, window, cx| {
                                    p.update(cx, |this, cx| {
                                        this.load = Load::Loading;
                                        this.reload(window, cx);
                                        cx.notify();
                                    });
                                }),
                        ),
                    )
                    .into_any_element()
            }
            Load::Ready(backups) => v_flex()
                .w_full()
                .child(self.render_ready_summary(backups, panel.clone(), cx))
                .child(self.render_custom_folders(backups, panel, cx))
                .into_any_element(),
        }
    }

    fn render_ready_summary(
        &self,
        backups: &GameBackups,
        panel: Entity<Self>,
        cx: &App,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let mono = theme.mono_font_family.clone();
        let warn_fg = legible(
            theme.warning,
            &[theme.secondary, theme.background],
            ICON_CONTRAST,
            cx,
        );
        let matched = backups.title.is_some();
        let busy = self.is_busy();
        let folder = backups.folder.clone();
        let pad_x = if self.embedded { rems(1.0) } else { rems(0.0) };
        let pad_y = if self.embedded {
            rems(0.85)
        } else {
            rems(0.25)
        };

        let title_line = match &backups.title {
            Some(title) => h_flex()
                .gap_2()
                .items_center()
                .min_w_0()
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .truncate()
                        .child(title.clone()),
                )
                .when(backups.chosen || backups.using_custom_title, |row| {
                    row.child(neutral_capsule_tag(t("ui.backups.match_custom"), cx))
                }),
            None => h_flex()
                .gap_1p5()
                .items_center()
                .min_w_0()
                .child(
                    Icon::new(IconName::TriangleAlert)
                        .xsmall()
                        .flex_shrink_0()
                        .text_color(warn_fg),
                )
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .truncate()
                        .child(t("ui.backups.no_match")),
                ),
        };

        let fg = cx.theme().foreground;
        let prefix_row = backups.wine_prefix.clone().map(|prefix| {
            let full: SharedString = prefix.display().to_string().into();
            let copy_text = full.clone();
            let open_tip: SharedString =
                format!("{}\n{full}", t("ui.backups.open_folder_short")).into();
            let open_path = prefix;
            h_flex()
                .min_w_0()
                .max_w_full()
                .items_center()
                .gap_1()
                .child(
                    h_flex()
                        .id("ludusavi-prefix-path")
                        .keyboard_focusable(cx)
                        .cursor_pointer()
                        .min_w_0()
                        .items_center()
                        .gap_1p5()
                        .text_xs()
                        .text_color(muted)
                        .font_family(mono)
                        .hover(move |s| s.text_color(fg).underline())
                        .tooltip(move |window, cx| plain_tooltip(open_tip.clone(), window, cx))
                        .on_click(move |_, window, cx| {
                            open_folder(open_path.clone(), window, cx);
                        })
                        .child(Icon::new(IconName::FolderOpen).xsmall().flex_shrink_0())
                        .child(div().min_w_0().truncate().child(full)),
                )
                .child(
                    Button::new("ludusavi-copy-prefix-path")
                        .ghost()
                        .xsmall()
                        .compact()
                        .rounded(CAPSULE_RADIUS)
                        .flex_shrink_0()
                        .icon(IconName::Copy)
                        .tooltip(t("ui.logs.copy"))
                        .on_click(move |_, window, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copy_text.to_string()));
                            window
                                .push_notification(Notification::success(t("ui.logs.copied")), cx);
                        }),
                )
        });

        let toggle_panel = panel.clone();
        let change_btn = matched.then(|| {
            Button::new("ludusavi-change-title")
                .outline()
                .small()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::Search)
                .label(t("ui.backups.change_match"))
                .selected(self.picking)
                .on_click(move |_, window, cx| {
                    toggle_panel.update(cx, |this, cx| {
                        this.picking = !this.picking;
                        if this.picking && this.results.is_none() {
                            this.run_search(window, cx);
                        }
                        cx.notify();
                    });
                })
        });

        let actions = if matched {
            let backup_panel = panel.clone();
            h_flex()
                .gap_2()
                .flex_wrap()
                .child(
                    Button::new("ludusavi-back-up")
                        .primary()
                        .small()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::DatabaseBackup)
                        .label(if self.backing_up {
                            t("ui.backups.backing_up")
                        } else {
                            t("ui.backups.back_up_now")
                        })
                        .loading(self.backing_up)
                        .disabled(busy)
                        .on_click(move |_, window, cx| {
                            backup_panel.update(cx, |this, cx| this.back_up(window, cx));
                        }),
                )
                .when_some(folder, |row, folder| {
                    row.child(
                        Button::new("ludusavi-open-folder")
                            .outline()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::FolderOpen)
                            .label(t("ui.backups.open_folder_short"))
                            .on_click(move |_, window, cx| {
                                open_folder(folder.clone(), window, cx);
                            }),
                    )
                })
        } else {
            let find_panel = panel.clone();
            h_flex().gap_2().flex_wrap().child(
                Button::new("ludusavi-find-title")
                    .primary()
                    .small()
                    .rounded(CAPSULE_RADIUS)
                    .icon(IconName::Search)
                    .label(t("ui.backups.find_title"))
                    .selected(self.picking)
                    .on_click(move |_, window, cx| {
                        find_panel.update(cx, |this, cx| {
                            this.picking = !this.picking;
                            if this.picking && this.results.is_none() {
                                this.run_search(window, cx);
                            }
                            cx.notify();
                        });
                    }),
            )
        };

        let header = v_flex()
            .w_full()
            .px(pad_x)
            .py(pad_y)
            .gap_3()
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .items_start()
                    .justify_between()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(title_line)
                            .children(prefix_row),
                    )
                    .children(change_btn),
            )
            .child(actions);

        v_flex()
            .w_full()
            .child(header)
            .when(self.picking, |col| {
                col.child(self.render_picker(backups.chosen, panel, cx))
            })
            .into_any_element()
    }

    fn render_picker(&self, chosen: bool, panel: Entity<Self>, cx: &App) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let hairline = hairline_color(cx);
        let shelf_bg = theme.muted.opacity(0.45);
        let results = self.results.clone().unwrap_or_default();

        let list = if self.searching {
            div()
                .text_xs()
                .text_color(muted)
                .child(t("ui.backups.searching"))
                .into_any_element()
        } else if self.results.is_some() && results.is_empty() {
            div()
                .text_xs()
                .text_color(muted)
                .child(t("ui.backups.no_results"))
                .into_any_element()
        } else {
            let mono = theme.mono_font_family.clone();
            v_flex()
                .gap_0p5()
                .children(results.into_iter().enumerate().map(|(i, found)| {
                    let title = found.title.clone();
                    let score_text = found.score.map(|s| format!("{:.0}%", s * 100.0));
                    let p = panel.clone();
                    Button::new(("ludusavi-result", i))
                        .ghost()
                        .small()
                        .rounded(CAPSULE_RADIUS)
                        .w_full()
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(div().min_w_0().truncate().text_xs().child(title.clone()))
                                .when_some(score_text, |row, score| {
                                    row.child(
                                        div()
                                            .flex_shrink_0()
                                            .text_xs()
                                            .font_family(mono.clone())
                                            .text_color(muted)
                                            .child(score),
                                    )
                                }),
                        )
                        .on_click(move |_, window, cx| {
                            let chosen = title.clone();
                            p.update(cx, |this, cx| {
                                this.choose_title(Some(chosen), window, cx);
                            });
                        })
                }))
                .into_any_element()
        };

        let search_panel = panel.clone();
        let auto_panel = panel.clone();
        let shelf = v_flex()
            .w_full()
            .gap_2()
            .bg(shelf_bg)
            .when(self.embedded, |d| {
                d.px_4().py_3().border_t_1().border_color(hairline)
            })
            .when(!self.embedded, |d| {
                d.mt_2().px_3().py_3().rounded(theme.radius)
            })
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .px_2()
                            .rounded_full()
                            .bg(theme.background)
                            .border_1()
                            .border_color(hairline_strong(cx))
                            .child(Input::new(&self.search).small().appearance(false)),
                    )
                    .child(
                        Button::new("ludusavi-search")
                            .outline()
                            .small()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::Search)
                            .label(t("ui.backups.search"))
                            .loading(self.searching)
                            .on_click(move |_, window, cx| {
                                search_panel.update(cx, |this, cx| this.run_search(window, cx));
                            }),
                    ),
            )
            .child(list)
            .when(chosen, |col| {
                col.child(
                    h_flex().child(
                        Button::new("ludusavi-automatic")
                            .ghost()
                            .xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::Undo2)
                            .label(t("ui.backups.use_automatic"))
                            .on_click(move |_, window, cx| {
                                auto_panel.update(cx, |this, cx| {
                                    this.choose_title(None, window, cx);
                                });
                            }),
                    ),
                )
            });
        shelf.into_any_element()
    }
}

impl Render for SaveBackupsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = cx.entity();
        let summary = self.render_summary(panel.clone(), cx);
        let show_after_session = !self.embedded && self.is_matched();
        let after_session_row = show_after_session.then(|| {
            let after_session = backend(cx).settings.game(&self.id).ludusavi_auto_backup;
            let p = panel.clone();
            h_flex()
                .w_full()
                .py_3()
                .gap_3()
                .items_center()
                .justify_between()
                .border_t_1()
                .border_color(hairline_color(cx))
                .child(info_tip_cluster(
                    "ludusavi-after-session",
                    t("ui.backups.after_session"),
                    t("ui.backups.after_session_help"),
                    false,
                    cx,
                ))
                .child(
                    Switch::new("ludusavi-after-session")
                        .checked(after_session)
                        .accessibility_label(t("ui.backups.after_session"))
                        .on_change(move |v: &bool, _, cx| {
                            let v = *v;
                            p.update(cx, |this, cx| this.set_after_session(v, cx));
                        }),
                )
        });
        let history = self.render_history(panel, self.embedded, cx);
        let hairline = hairline_color(cx);

        v_flex()
            .w_full()
            .when(!self.embedded, |d| d.gap_4().py_2())
            .child(summary)
            .children(after_session_row)
            .when_some(history, |col, hist| {
                col.child(
                    div()
                        .w_full()
                        .when(!self.embedded, |d| {
                            d.pt_3().border_t_1().border_color(hairline)
                        })
                        .when(self.embedded, |d| d.border_t_1().border_color(hairline))
                        .child(hist),
                )
            })
    }
}
