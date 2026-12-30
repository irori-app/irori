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
use irori_ui::theme::UiColors;

use super::tabs_manager::preset_for_tab;
use super::{LibraryView, helpers};
use crate::{LibraryEvent, dialogs};

struct DuplicateCount(usize);
impl gpui_kit::Render for DuplicateCount {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut label = t("library.duplicates.open");
        if self.0 > 0 {
            label = format!("{label}  ·  {}", self.0).into();
        }
        helpers::add_game_menu_row(IconName::Copy, UiColors::of(cx).warning, label, cx)
    }
}
impl LibraryView {
    fn widget_actions(
        &self,
        muted: Hsla,
        cx: &Context<Self>,
    ) -> impl Iterator<Item = Button> + use<> {
        self.home_button(cx)
            .into_iter()
            .chain(widget_button(muted, cx))
    }
    fn home_button(&self, cx: &Context<Self>) -> Option<Button> {
        if !self
            .dashboard(cx)?
            .in_zone(irori_core::settings::widgets::Zone::Home)
        {
            return None;
        }
        Some(
            Button::new("widgets-home")
                .small()
                .ghost()
                .rounded_full()
                .icon(IconName::House)
                .tooltip(t("addons.studio.start"))
                .on_click(cx.listener(|s, _, _, cx| {
                    s.widget_home = !s.widget_home;
                    cx.notify()
                })),
        )
    }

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
            let counts = &self.frame.chip_counts;
            let tab_total = active_tab
                .as_ref()
                .and_then(|tab| {
                    if let Some(p) = preset_for_tab(tab) {
                        return counts.preset(p);
                    }
                    match tab {
                        crate::views::TabKey::Collection(id) => Some(counts.collection(id)),
                        crate::views::TabKey::ManualCollection(n) => {
                            Some(counts.manual_collection(n))
                        }
                        _ => None,
                    }
                })
                .unwrap_or(total);
            t_args(
                "library.header.narrowed_count",
                &[
                    ("shown", &shown.to_string()),
                    ("total", &tab_total.to_string()),
                ],
            )
        });

        let c = UiColors::of(cx);
        let magenta = cx.theme().magenta;
        let view = cx.entity().downgrade();
        let menu_view = view.clone();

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
                        .text_color(c.muted)
                        .child(label),
                )
                .child(div().w(px(1.)).h(rems(0.95)).mx_0p5().bg(c.hairline))
            })
            .children(self.widget_actions(c.muted, cx))
            .child(
                Button::new("library-refresh")
                    .debug_selector(|| "library-refresh".into())
                    .small()
                    .ghost()
                    .rounded_full()
                    .text_color(c.muted)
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
                    .when(self.add_open, |b| b.primary())
                    .when(!self.add_open, |b| b.outline())
                    .rounded_full()
                    .icon(IconName::Plus)
                    .dropdown_caret(true)
                    .when(!compact, |b| b.label(t("library.header.add")))
                    .when(compact, |b| {
                        // Override gpui-component's square icon-only `size_6()` width so
                        // both the Plus icon and dropdown caret fit unclipped inside the pill.
                        b.w_auto()
                            .px_2()
                            .accessibility_label(t("library.header.add_game"))
                            .tooltip(t("library.header.add_game"))
                    })
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, cx| {
                        use gpui_kit::AppContext as _;
                        let count = cx.new(|cx| {
                            let b = irori_ui::backend(cx);
                            let task = irori_ui::run(cx, async move {
                                let other = b.clone();
                                Ok(b.spawn_blocking(move || other.duplicate_games().len())
                                    .await?)
                            });
                            cx.spawn(async move |weak, cx| {
                                if let Ok(n) = task.await
                                    && n > 0
                                {
                                    weak.update(cx, |this: &mut DuplicateCount, cx| {
                                        this.0 = n;
                                        cx.notify();
                                    })
                                    .ok();
                                }
                            })
                            .detach();
                            DuplicateCount(0)
                        });
                        let view = view.clone();
                        let item = |icon: IconName, tint: Hsla, key: &'static str| {
                            let label: SharedString = t(key);
                            PopupMenuItem::element(move |_: &mut Window, cx: &mut App| {
                                helpers::add_game_menu_row(icon, tint, label.clone(), cx)
                            })
                        };
                        type OpenAction = (IconName, Hsla, &'static str, fn(&mut Window, &mut App));
                        let open_actions: [OpenAction; 3] = [
                            (
                                IconName::Plus,
                                c.primary,
                                "library.header.add_game",
                                irori_ui::import_dialogs::open_add_game_dialog,
                            ),
                            (
                                IconName::Sparkles,
                                magenta,
                                "library.collection.new_button",
                                |w, cx| dialogs::collection::open_collection_dialog(None, w, cx),
                            ),
                            (
                                IconName::FolderPlus,
                                c.info,
                                "library.sideload.scan_folder_chip",
                                irori_ui::import_dialogs::open_add_folder_dialog,
                            ),
                        ];
                        for (ix, (icon, tint, key, open)) in open_actions.into_iter().enumerate() {
                            if ix == 2 {
                                menu = menu.separator();
                            }
                            menu = menu
                                .item(item(icon, tint, key).on_click(move |_, w, cx| open(w, cx)));
                        }
                        if gog_signed_in {
                            menu = menu.item(
                                item(
                                    IconName::FolderInput,
                                    c.success,
                                    "library.header.import_installers",
                                )
                                .on_click(move |_, _, cx| {
                                    view.update(cx, |_, cx| {
                                        cx.emit(LibraryEvent::RequestImportInstallers)
                                    })
                                    .ok();
                                }),
                            );
                        }
                        menu.separator().item(
                            PopupMenuItem::element(move |_, _| count.clone()).on_click(
                                |_, window, cx| {
                                    dialogs::duplicates::open_duplicates_dialog(window, cx)
                                },
                            ),
                        )
                    })
                    .on_open_change(move |open, _, cx| {
                        menu_view
                            .update(cx, |v, cx| {
                                v.add_open = *open;
                                cx.notify();
                            })
                            .ok();
                    }),
            )
            .into_any_element()
    }
}

fn widget_button(muted: Hsla, cx: &App) -> Option<Button> {
    let open = irori_ui::hooks::addons::hook(cx, |a| a.widget_editor)?;
    if irori_ui::backend(cx).boot_guard.is_suppressed() || irori_ui::models::viewer_mode(cx) {
        return None;
    }
    Some(
        Button::new("library-widgets")
            .debug_selector(|| "library-widgets".into())
            .small()
            .ghost()
            .rounded_full()
            .text_color(muted)
            .icon(IconName::Grid3x3)
            .tooltip(t("addons.widgets.title"))
            .on_click(move |_, w, cx| open(w, cx)),
    )
}
