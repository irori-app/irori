//! Right-aligned library toolbar utilities: optional narrowed counter, ghost
//! Refresh button, and unified `+ Add ▾` dropdown pill.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, App, Context, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Styled as _, Window, div, px, rems,
};
use irori_core::Runner;
use irori_ui::i18n::{t, t_args};
use irori_ui::models;

use super::{LibraryView, helpers};
use crate::{LibraryEvent, dialogs};

impl LibraryView {
    /// Whether the library toolbar is narrow enough (`< 52 rem`) that
    /// secondary labels (`+ Add`) collapse to compact icon-only controls.
    pub(super) fn is_compact_toolbar(&self, window: &Window) -> bool {
        let rem_px = f32::from(window.rem_size()).max(1.);
        let width_px = if self.viewport.width > px(0.) {
            f32::from(self.viewport.width)
        } else {
            f32::from(irori_ui::style::visible_size(window).width)
        };
        (width_px / rem_px) < 52.0
    }

    /// Right-aligned library utilities: optional narrowed count when search or
    /// extra filters narrow the active tab, ghost Refresh, and unified `+ Add ▾`
    /// dropdown pill (collapsing to `+ ▾` when `compact`).
    pub(super) fn render_header_actions(
        &self,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (total, refreshing, user) = {
            let lib = models(cx).library.read(cx);
            (lib.snapshot.len(), lib.refreshing, lib.user.clone())
        };
        let shown = self.frame.games.len();
        let filter = self.filters.read(cx).filter().clone();
        // Installing from GOG offline installers needs the GOG library.
        let gog_signed_in = models(cx)
            .accounts
            .read(cx)
            .users
            .get(&Runner::Gog)
            .is_some_and(Option::is_some);
        let col_tabs = crate::views::all_collection_tabs(&user);
        let active_tab =
            crate::chips::active_tab_for_collections(&filter, self.active_tab.as_ref(), &col_tabs);
        let extra_chips = crate::chips::active_filter_chips(&filter, active_tab.as_ref(), &user);
        let has_query = !filter.query.trim().is_empty();
        // Never repeat the count already displayed on the active collection tab.
        // Only show a compact "{shown} of {total}" counter when search or extra
        // filters actually narrow the current view.
        let narrowed_label = (total > 0 && (has_query || !extra_chips.is_empty())).then(|| {
            let tab_total = match active_tab.as_ref() {
                Some(crate::views::TabKey::All) => {
                    self.frame.chip_counts.preset(crate::chips::PresetChip::All)
                }
                Some(crate::views::TabKey::Installed) => self
                    .frame
                    .chip_counts
                    .preset(crate::chips::PresetChip::Installed),
                Some(crate::views::TabKey::Favorites) => self
                    .frame
                    .chip_counts
                    .preset(crate::chips::PresetChip::Favourites),
                Some(crate::views::TabKey::Emulated) => self
                    .frame
                    .chip_counts
                    .preset(crate::chips::PresetChip::Emulated),
                Some(crate::views::TabKey::Collection(id)) => {
                    Some(self.frame.chip_counts.collection(id))
                }
                Some(crate::views::TabKey::ManualCollection(name)) => {
                    Some(self.frame.chip_counts.manual_collection(name))
                }
                _ => None,
            }
            .unwrap_or(total);
            t_args(
                "library.header.narrowed_count",
                &[
                    ("shown", &shown.to_string()),
                    ("total", &tab_total.to_string()),
                ],
            )
        });

        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let primary_tint = theme.primary;
        let magenta_tint = theme.magenta;
        let info_tint = theme.info;
        let success_tint = theme.success;
        let warning_tint = theme.warning;
        let divider = irori_ui::surface::hairline_color(cx);
        let view = cx.entity().downgrade();

        h_flex()
            .debug_selector(|| "library-header-actions".into())
            .gap_1p5()
            .items_center()
            .flex_shrink_0()
            .when_some(narrowed_label, |el, label| {
                el.child(
                    div()
                        .debug_selector(|| "library-narrowed-count".into())
                        .text_xs()
                        .font_medium()
                        .text_color(muted)
                        .child(label),
                )
                .child(div().w(px(1.)).h(rems(0.95)).mx_0p5().bg(divider))
            })
            .child(
                Button::new("library-refresh")
                    .debug_selector(|| "library-refresh".into())
                    .small()
                    .ghost()
                    .rounded_full()
                    .text_color(muted)
                    .icon(IconName::RefreshCw)
                    .tooltip(if refreshing {
                        t("library.header.refreshing")
                    } else {
                        t("library.header.refresh")
                    })
                    .loading(refreshing)
                    .on_click(|_, _, cx| irori_ui::models::refresh_library(false, cx)),
            )
            .child(
                Button::new("library-add-game")
                    .debug_selector(|| "library-add-game".into())
                    .small()
                    .outline()
                    .rounded_full()
                    .icon(IconName::Plus)
                    .dropdown_caret(true)
                    .when(!compact, |b| b.label(t("library.header.add")))
                    .when(compact, |b| {
                        b.accessibility_label(t("library.header.add_game"))
                            .tooltip(t("library.header.add_game"))
                    })
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                        let view = view.clone();
                        let row = |icon: IconName, tint: Hsla, label: SharedString| {
                            move |_: &mut Window, cx: &mut App| {
                                helpers::add_game_menu_row(icon, tint, label.clone(), cx)
                            }
                        };
                        menu = menu
                            .item(
                                PopupMenuItem::element(row(
                                    IconName::Plus,
                                    primary_tint,
                                    t("library.header.add_game"),
                                ))
                                .on_click(|_, window, cx| {
                                    dialogs::sideload::open_add_game_dialog(window, cx)
                                }),
                            )
                            .item(
                                PopupMenuItem::element(row(
                                    IconName::Sparkles,
                                    magenta_tint,
                                    t("library.collection.new_button"),
                                ))
                                .on_click(|_, window, cx| {
                                    dialogs::collection::open_collection_dialog(None, window, cx)
                                }),
                            )
                            .item(
                                PopupMenuItem::element(row(
                                    IconName::FolderPlus,
                                    info_tint,
                                    t("library.sideload.scan_folder_chip"),
                                ))
                                .on_click(|_, window, cx| {
                                    dialogs::folder::open_add_folder_dialog(window, cx)
                                }),
                            );
                        if gog_signed_in {
                            menu = menu.item(
                                PopupMenuItem::element(row(
                                    IconName::FolderInput,
                                    success_tint,
                                    t("library.header.import_installers"),
                                ))
                                .on_click(move |_, _, cx| {
                                    view.update(cx, |_, cx| {
                                        cx.emit(LibraryEvent::RequestImportInstallers)
                                    })
                                    .ok();
                                }),
                            );
                        }
                        menu.separator().item(
                            PopupMenuItem::element(row(
                                IconName::Copy,
                                warning_tint,
                                t("library.duplicates.open"),
                            ))
                            .on_click(|_, window, cx| {
                                dialogs::duplicates::open_duplicates_dialog(window, cx)
                            }),
                        )
                    }),
            )
            .into_any_element()
    }
}
