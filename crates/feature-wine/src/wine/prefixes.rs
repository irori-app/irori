//! The Wine & Proton manager's `Prefixes` tab: every Wine prefix with the
//! installed games running in it, from [`Backend::wine_prefixes`], plus direct
//! safe Trash removal for unused prefixes.
//!
//! [`Backend::wine_prefixes`]: irori_services::Backend::wine_prefixes

use std::ops::Range;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex, v_virtual_list};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    SharedString, Size, StatefulInteractiveElement as _, Styled as _, Window, div, px, rems, size,
};
use irori_services::prefixes::PrefixEntry;
use irori_ui::Route;
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hover_wash;
use irori_ui::theme::UiColors;

use super::WineManagerView;
use super::installed::shorten_home;
use super::ui::{
    PillTone, add_game_menu_items, circle_halo, danger_ghost_button, eid, empty_state_box,
    loading_row, muted_xs, no_match_row, pill, pill_btn, search_input, seg_button, seg_group,
};
use crate::common::{info_tip, plain_tooltip, row_between, title_sm};

/// Height of one row in rem: name + status pills, path, and optional single-line game chips.
const ROW_REMS: f32 = 5.75;
/// Maximum game chips displayed inline on desktop vs compact/Deck widths.
const MAX_INLINE_GAME_CHIPS_WIDE: usize = 5;
const MAX_INLINE_GAME_CHIPS_NARROW: usize = 2;
const PREFIX_NARROW_WIDTH_REM: f32 = 58.;
/// Minimum viewport width to promote `Snapshots` inline on active prefix rows.
const PREFIX_WIDE_ACTIONS_REM: f32 = 60.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PrefixFilter {
    All,
    InUse,
    Unused,
}

/// What the Prefixes view shows.
pub(super) enum PrefixState {
    Loading,
    Loaded {
        list: Rc<Vec<PrefixEntry>>,
        visible: Rc<Vec<usize>>,
        sizes: Rc<Vec<Size<Pixels>>>,
        row_height: Pixels,
    },
}

/// Indices into `list` matching `query` and `filter`.
pub(super) fn filter_prefixes(
    list: &[PrefixEntry],
    query: &str,
    filter: PrefixFilter,
) -> Vec<usize> {
    let needle = query.trim().to_lowercase();
    list.iter()
        .enumerate()
        .filter(|(_, entry)| match filter {
            PrefixFilter::All => true,
            PrefixFilter::InUse => !entry.unused(),
            PrefixFilter::Unused => entry.unused(),
        })
        .filter(|(_, entry)| {
            needle.is_empty()
                || entry.name().to_lowercase().contains(&needle)
                || entry
                    .path
                    .display()
                    .to_string()
                    .to_lowercase()
                    .contains(&needle)
                || entry
                    .games
                    .iter()
                    .any(|(_, title)| title.to_lowercase().contains(&needle))
                || entry
                    .former
                    .iter()
                    .any(|title| title.to_lowercase().contains(&needle))
        })
        .map(|(ix, _)| ix)
        .collect()
}

/// Optional text subtitle for a prefix with no currently installed games.
/// Omits redundant subtitles already communicated by status pills (`Default`,
/// `Launcher`, `Unused`).
pub(super) fn former_subtitle(entry: &PrefixEntry) -> Option<SharedString> {
    if entry.games.is_empty() && !entry.former.is_empty() {
        Some(t_args(
            "manage.wine.prefixes.former",
            &[("games", &entry.former.join(", "))],
        ))
    } else {
        None
    }
}

/// Format a segmented filter label without rendering noisy `(0)` counts.
pub(super) fn filter_tab_label(label: SharedString, count: usize) -> SharedString {
    if count > 0 {
        format!("{label} ({count})").into()
    } else {
        label
    }
}

impl WineManagerView {
    /// Total prefixes and how many are currently unused, once loaded.
    pub(super) fn prefix_counts(&self) -> Option<(usize, usize)> {
        match &self.prefixes {
            Some(PrefixState::Loaded { list, .. }) => {
                Some((list.len(), list.iter().filter(|e| e.unused()).count()))
            }
            _ => None,
        }
    }

    /// Recompute visible indices and virtual row sizes for the current search
    /// query and status filter.
    pub(super) fn refresh_prefix_filter(&mut self, cx: &mut Context<Self>) {
        let query = self.prefix_search.read(cx).value().to_string();
        if let Some(PrefixState::Loaded {
            list,
            visible,
            sizes,
            row_height,
        }) = &mut self.prefixes
        {
            let unused_count = list.iter().filter(|e| e.unused()).count();
            if unused_count == 0 && self.prefix_filter == PrefixFilter::Unused {
                self.prefix_filter = PrefixFilter::All;
            }
            let indices = filter_prefixes(list, &query, self.prefix_filter);
            *sizes = Rc::new(vec![size(px(0.), *row_height); indices.len()]);
            *visible = Rc::new(indices);
            cx.notify();
        }
    }

    /// Read the prefixes again (on open, Refresh, trash, and library/settings changes).
    pub(super) fn load_prefixes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.prefixes.is_none() {
            self.prefixes = Some(PrefixState::Loading);
            cx.notify();
        }
        let backend = irori_ui::backend(cx);
        let task =
            irori_ui::state::run_infallible(cx, async move { backend.wine_prefixes().await });
        self.prefixes_task = Some(cx.spawn_in(window, async move |this, cx| {
            let list = task.await.unwrap_or_default();
            let _ = this.update_in(cx, |this, window, cx| {
                let row_height = window.rem_size() * ROW_REMS;
                let unused_count = list.iter().filter(|e| e.unused()).count();
                if unused_count == 0 && this.prefix_filter == PrefixFilter::Unused {
                    this.prefix_filter = PrefixFilter::All;
                }
                let query = this.prefix_search.read(cx).value().to_string();
                let indices = filter_prefixes(&list, &query, this.prefix_filter);
                let sizes = Rc::new(vec![size(px(0.), row_height); indices.len()]);
                this.prefixes = Some(PrefixState::Loaded {
                    list: Rc::new(list),
                    visible: Rc::new(indices),
                    sizes,
                    row_height,
                });
                cx.notify();
            });
        }));
    }

    fn render_prefix_rows(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(PrefixState::Loaded { list, visible, .. }) = &self.prefixes else {
            return Vec::new();
        };
        let width = self.viewport_dims(window).width;
        let rem = window.rem_size();
        let max_chips = if width > px(0.) && width / rem < PREFIX_NARROW_WIDTH_REM {
            MAX_INLINE_GAME_CHIPS_NARROW
        } else {
            MAX_INLINE_GAME_CHIPS_WIDE
        };
        let wide_actions = width == px(0.) || width / rem >= PREFIX_WIDE_ACTIONS_REM;
        let (list, visible) = (list.clone(), visible.clone());
        range
            .filter_map(|row| {
                Some(self.render_prefix_row(
                    row,
                    list.get(*visible.get(row)?)?,
                    max_chips,
                    wide_actions,
                    cx,
                ))
            })
            .collect()
    }

    fn render_prefix_actions(
        &self,
        ix: usize,
        entry: &PrefixEntry,
        wide_actions: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let unused = entry.unused();
        let promote_default = !entry.is_launcher && !unused;
        let promote_snapshots = wide_actions && !unused;
        let details = entry.clone();
        let open_path = entry.path.clone();
        let default_path = entry.path.clone();
        let is_default = entry.is_default;
        let snap_path = entry.path.clone();
        let snap_name = entry.name();
        let trash_path = entry.path.clone();
        let trash_name = entry.name();
        let more_btn = prefix_more_button(
            ix,
            entry.path.clone(),
            entry.name(),
            entry.is_default,
            !entry.is_launcher && !promote_default,
            !promote_snapshots,
        );

        h_flex()
            .gap_1()
            .items_center()
            .flex_shrink_0()
            .when(promote_default, |row| {
                let (label, icon) = if is_default {
                    (t("manage.wine.prefixes.clear_default"), IconName::X)
                } else {
                    (t("manage.wine.prefixes.set_default"), IconName::Star)
                };
                row.child(
                    pill_btn(eid("prefix-default", ix), label)
                        .debug_selector(move || format!("prefix-default-{ix}"))
                        .ghost()
                        .icon(icon)
                        .on_click(move |_, window, cx| {
                            let next =
                                (!is_default).then(|| default_path.to_string_lossy().into_owned());
                            irori_ui::default_prefix_switch::request_default_prefix_switch(
                                next, None, window, cx,
                            );
                        }),
                )
            })
            .child(
                pill_btn(eid("prefix-details", ix), t("manage.wine.prefixes.details"))
                    .debug_selector(move || format!("prefix-details-{ix}"))
                    .outline()
                    .on_click(move |_, w, cx| super::prefix_detail::open(details.clone(), w, cx)),
            )
            .when(wide_actions, |row| {
                row.child(
                    pill_btn(
                        eid("prefix-open", ix),
                        t("manage.wine.prefixes.open_folder"),
                    )
                    .ghost()
                    .icon(IconName::FolderOpen)
                    .on_click(move |_, _, cx| cx.open_with_system(&open_path)),
                )
            })
            .when(promote_snapshots, |row| {
                row.child(
                    pill_btn(
                        eid("prefix-snapshots", ix),
                        t("manage.wine.prefixes.snapshots_inline"),
                    )
                    .debug_selector(move || format!("prefix-snapshots-{ix}"))
                    .ghost()
                    .icon(IconName::Clock)
                    .on_click(move |_, window, cx| {
                        irori_ui::prefix_backup::open_prefix_snapshots_dialog(
                            snap_path.clone(),
                            Some(snap_name.clone()),
                            window,
                            cx,
                        );
                    }),
                )
            })
            .when(unused, |row| {
                row.child(
                    danger_ghost_button(eid("prefix-trash", ix), cx)
                        .debug_selector(move || format!("prefix-trash-{ix}"))
                        .icon(IconName::Trash)
                        .label(t("manage.wine.prefixes.trash"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.confirm_trash_prefix(
                                trash_name.clone(),
                                trash_path.clone(),
                                window,
                                cx,
                            );
                        })),
                )
            })
            .child(more_btn)
            .into_any_element()
    }

    fn render_prefix_row(
        &self,
        ix: usize,
        entry: &PrefixEntry,
        max_chips: usize,
        wide_actions: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let (mono, hover) = (cx.theme().mono_font_family.clone(), hover_wash(cx));
        let unused = entry.unused();
        let full_path: SharedString = entry.path.display().to_string().into();

        let halo_tone = if entry.is_default {
            Some(PillTone::Primary)
        } else if unused {
            Some(PillTone::Warning)
        } else {
            None
        };

        let usage_line: Option<AnyElement> = if !entry.games.is_empty() {
            let shown = entry.games.iter().take(max_chips);
            let overflow: Vec<_> = entry.games.iter().skip(max_chips).cloned().collect();
            Some(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .gap_1p5()
                    .items_center()
                    .child(
                        h_flex()
                            .min_w_0()
                            .gap_1p5()
                            .items_center()
                            .overflow_hidden()
                            .children(shown.enumerate().map(|(gix, (game_id, title))| {
                                let game_id = game_id.clone();
                                Button::new(eid("prefix-game", format!("{ix}-{gix}")))
                                    .outline()
                                    .xsmall()
                                    .rounded_full()
                                    .icon(
                                        Icon::new(IconName::Gamepad2)
                                            .xsmall()
                                            .text_color(c.primary),
                                    )
                                    .label(SharedString::from(title.clone()))
                                    .on_click(move |_, _, cx| {
                                        irori_ui::navigate(Route::Game(game_id.clone()), cx)
                                    })
                            })),
                    )
                    .when(!overflow.is_empty(), |row| {
                        let extra = overflow.len();
                        row.child(
                            div().flex_shrink_0().child(
                                Button::new(eid("prefix-games-more", ix))
                                    .debug_selector(move || format!("prefix-games-more-{ix}"))
                                    .outline()
                                    .xsmall()
                                    .rounded_full()
                                    .label(format!("+{extra}"))
                                    .dropdown_menu(move |menu, _, _| {
                                        add_game_menu_items(menu, &overflow)
                                    }),
                            ),
                        )
                    })
                    .into_any_element(),
            )
        } else {
            former_subtitle(entry).map(|sub| muted_xs(sub, cx).into_any_element())
        };

        let hover_full_path = full_path.clone();
        h_flex()
            .id(eid("prefix-row", ix))
            .w_full()
            .h(rems(ROW_REMS))
            .gap_3()
            .px_4()
            .items_center()
            .when(ix > 0, |r| r.border_t_1().border_color(c.hairline))
            .when(entry.is_default, |r| r.bg(c.primary.opacity(0.05)))
            .hover(move |s| s.bg(hover))
            .child(circle_halo(IconName::Folder, halo_tone, rems(1.8), cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .min_w_0()
                            .items_center()
                            .child(title_sm(entry.name()).min_w_0())
                            .when(entry.is_default, |r| {
                                r.child(pill(
                                    t("manage.wine.prefixes.default"),
                                    PillTone::Primary,
                                    false,
                                    cx,
                                ))
                            })
                            .when(entry.is_launcher, |r| {
                                r.child(pill(
                                    t("manage.wine.prefixes.launcher"),
                                    PillTone::Info,
                                    false,
                                    cx,
                                ))
                            })
                            .when(unused, |r| {
                                r.child(pill(
                                    t("manage.wine.prefixes.tag.unused"),
                                    PillTone::Warning,
                                    true,
                                    cx,
                                ))
                            }),
                    )
                    .child(
                        muted_xs(shorten_home(&full_path), cx)
                            .font_family(mono)
                            .id(eid("prefix-path", ix))
                            .tooltip(move |window, cx| {
                                plain_tooltip(hover_full_path.clone(), window, cx)
                            }),
                    )
                    .children(usage_line),
            )
            .child(self.render_prefix_actions(ix, entry, wide_actions, cx))
            .into_any_element()
    }

    /// The Prefixes view body, which owns its scrolling.
    pub(super) fn render_prefixes(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(PrefixState::Loaded {
            visible,
            sizes,
            row_height,
            ..
        }) = &mut self.prefixes
        {
            let target_height = window.rem_size() * ROW_REMS;
            if *row_height != target_height {
                *row_height = target_height;
                *sizes = Rc::new(vec![size(px(0.), target_height); visible.len()]);
            }
        }
        let body: AnyElement = match &self.prefixes {
            None | Some(PrefixState::Loading) => loading_row(t("manage.wine.prefixes.loading"), cx),
            Some(PrefixState::Loaded { list, .. }) if list.is_empty() => v_flex()
                .w_full()
                .items_center()
                .gap_3()
                .child(empty_state_box(
                    t("manage.wine.prefixes.empty.title"),
                    t("manage.wine.prefixes.empty.description"),
                ))
                .child(
                    pill_btn("prefixes-empty-import", t("manage.wine.prefixes.import"))
                        .outline()
                        .icon(IconName::ArchiveRestore)
                        .on_click(|_, window, cx| {
                            irori_ui::prefix_backup::open_restore_prefix_picker(
                                None, None, window, cx,
                            );
                        }),
                )
                .into_any_element(),
            Some(PrefixState::Loaded {
                list,
                visible,
                sizes,
                ..
            }) => {
                let total = list.len();
                let unused = list.iter().filter(|e| e.unused()).count();
                let in_use = total.saturating_sub(unused);
                let tabs = [
                    (
                        true,
                        "prefixes-filter-all",
                        t("manage.wine.prefixes.filter.all"),
                        total,
                        PrefixFilter::All,
                    ),
                    (
                        true,
                        "prefixes-filter-in-use",
                        t("manage.wine.prefixes.filter.in_use"),
                        in_use,
                        PrefixFilter::InUse,
                    ),
                    (
                        unused > 0,
                        "prefixes-filter-unused",
                        t("manage.wine.prefixes.filter.unused"),
                        unused,
                        PrefixFilter::Unused,
                    ),
                ];
                let filters = seg_group(cx).children(tabs.into_iter().filter(|t| t.0).map(
                    |(_, id, label, count, value)| {
                        seg_button(
                            id,
                            self.prefix_filter == value,
                            cx,
                            cx.listener(move |this, _, _, cx| {
                                if this.prefix_filter != value {
                                    this.prefix_filter = value;
                                    this.refresh_prefix_filter(cx);
                                }
                            }),
                        )
                        .child(filter_tab_label(label, count))
                    },
                ));

                v_flex()
                    .flex_1()
                    .min_h_0()
                    .gap_3()
                    .child(
                        row_between()
                            .gap_3()
                            .flex_wrap()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .flex_wrap()
                                    .child(filters)
                                    .child(info_tip(
                                        "wine-prefixes-hint",
                                        t("manage.wine.prefixes.hint"),
                                        cx,
                                    )),
                            )
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .flex_shrink_0()
                                    .child(
                                        pill_btn(
                                            "prefixes-import-btn",
                                            t("manage.wine.prefixes.import"),
                                        )
                                        .outline()
                                        .icon(IconName::ArchiveRestore)
                                        .on_click(
                                            |_, window, cx| {
                                                irori_ui::prefix_backup::open_restore_prefix_picker(
                                                    None, None, window, cx,
                                                );
                                            },
                                        ),
                                    )
                                    .child(div().w(rems(15.)).flex_shrink_0().child(search_input(
                                        &self.prefix_search,
                                        window,
                                        cx,
                                    ))),
                            ),
                    )
                    .child(
                        irori_ui::surface::surface_box(cx)
                            .w_full()
                            .overflow_hidden()
                            .map(|b| {
                                if visible.is_empty() {
                                    b.child(no_match_row(t("manage.wine.prefixes.no_match"), cx))
                                } else {
                                    b.flex_1().min_h_0().child(
                                        v_virtual_list(
                                            cx.entity(),
                                            "wine-prefixes",
                                            sizes.clone(),
                                            |this, range, window, cx| {
                                                this.render_prefix_rows(range, window, cx)
                                            },
                                        )
                                        .size_full(),
                                    )
                                }
                            }),
                    )
                    .into_any_element()
            }
        };

        v_flex()
            .debug_selector(|| "wine-prefixes-content".into())
            .w_full()
            .flex_1()
            .min_h_0()
            .child(self.render_prefixes_mode_strip(cx))
            .child(
                v_flex()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .px_6()
                    .py_3p5()
                    .child(body),
            )
            .into_any_element()
    }
}

fn prefix_more_button(
    ix: usize,
    path: std::path::PathBuf,
    name: String,
    is_default: bool,
    include_default_item: bool,
    include_snapshots_item: bool,
) -> impl IntoElement {
    Button::new(eid("prefix-more", ix))
        .ghost()
        .small()
        .rounded_full()
        .icon(IconName::Ellipsis)
        .tooltip(t("manage.wine.prefixes.actions"))
        .accessibility_label(t("manage.wine.prefixes.actions"))
        .dropdown_menu(move |mut menu, _, _| {
            let bp = path.clone();
            let bn = name.clone();
            let rp = path.clone();
            let sp = path.clone();
            let sn = name.clone();
            let mut has_top_group = false;
            if include_default_item {
                let dp = path.clone();
                let (label, icon) = if is_default {
                    (t("manage.wine.prefixes.clear_default"), IconName::X)
                } else {
                    (t("manage.wine.prefixes.set_default"), IconName::Star)
                };
                menu = menu.item(PopupMenuItem::new(label).icon(icon).on_click(
                    move |_, window, cx| {
                        let next = (!is_default).then(|| dp.to_string_lossy().into_owned());
                        irori_ui::default_prefix_switch::request_default_prefix_switch(
                            next, None, window, cx,
                        );
                    },
                ));
                has_top_group = true;
            }
            if include_snapshots_item {
                menu = menu.item(
                    PopupMenuItem::new(t("manage.wine.prefixes.snapshots"))
                        .icon(IconName::Clock)
                        .on_click(move |_, window, cx| {
                            irori_ui::prefix_backup::open_prefix_snapshots_dialog(
                                sp.clone(),
                                Some(sn.clone()),
                                window,
                                cx,
                            );
                        }),
                );
                has_top_group = true;
            }
            if has_top_group {
                menu = menu.separator();
            }
            menu.item(
                PopupMenuItem::new(t("manage.wine.prefixes.backup"))
                    .icon(IconName::FileArchive)
                    .on_click(move |_, window, cx| {
                        irori_ui::prefix_backup::open_backup_prefix_dialog(
                            bp.clone(),
                            Some(bn.clone()),
                            window,
                            cx,
                        );
                    }),
            )
            .item(
                PopupMenuItem::new(t("manage.wine.prefixes.restore"))
                    .icon(IconName::ArchiveRestore)
                    .on_click(move |_, window, cx| {
                        irori_ui::prefix_backup::open_restore_prefix_picker(
                            Some(rp.clone()),
                            None,
                            window,
                            cx,
                        );
                    }),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::{GameId, Runner};
    use std::path::PathBuf;

    fn entry(games: &[&str], former: &[&str]) -> PrefixEntry {
        PrefixEntry {
            path: PathBuf::from("/p/x"),
            games: games
                .iter()
                .map(|g| (GameId::new(Runner::Gog, *g), g.to_string()))
                .collect(),
            former: former.iter().map(|s| s.to_string()).collect(),
            is_default: false,
            is_launcher: false,
        }
    }

    #[test]
    fn former_subtitle_omits_redundant_status_lines() {
        crate::i18n::register();
        assert_eq!(former_subtitle(&entry(&["Hades"], &[])), None);
        assert_eq!(former_subtitle(&entry(&[], &[])), None);
        let mut def = entry(&[], &[]);
        def.is_default = true;
        assert_eq!(former_subtitle(&def), None);
        let mut launcher = entry(&[], &[]);
        launcher.is_launcher = true;
        assert_eq!(former_subtitle(&launcher), None);
        assert_eq!(
            former_subtitle(&entry(&[], &["Old"])),
            Some(t_args("manage.wine.prefixes.former", &[("games", "Old")]))
        );
    }

    #[test]
    fn filter_tab_label_omits_zero_count() {
        assert_eq!(filter_tab_label("All".into(), 0), "All");
        assert_eq!(filter_tab_label("All".into(), 4), "All (4)");
    }

    #[test]
    fn filter_prefixes_matches_status_and_search() {
        let used = PrefixEntry {
            path: PathBuf::from("/prefixes/hades"),
            games: vec![(GameId::new(Runner::Gog, "h"), "Hades II".into())],
            former: Vec::new(),
            is_default: false,
            is_launcher: false,
        };
        let unused = PrefixEntry {
            path: PathBuf::from("/prefixes/old"),
            games: Vec::new(),
            former: vec!["Cyberpunk 2077".into()],
            is_default: false,
            is_launcher: false,
        };
        let list = vec![used, unused];
        assert_eq!(filter_prefixes(&list, "", PrefixFilter::All), vec![0, 1]);
        assert_eq!(filter_prefixes(&list, "", PrefixFilter::InUse), vec![0]);
        assert_eq!(filter_prefixes(&list, "", PrefixFilter::Unused), vec![1]);
        assert_eq!(filter_prefixes(&list, "hades", PrefixFilter::All), vec![0]);
        assert_eq!(
            filter_prefixes(&list, "cyberpunk", PrefixFilter::All),
            vec![1]
        );
    }
}
