//! Flat hairline-divided row renderers for managed (Irori) and detected
//! (system) builds inside the `Installed` pane.

use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div,
};
use irori_core::{GameId, WineInstallation};
use irori_runtime::manager::Release;
use irori_ui::Route;
use irori_ui::i18n::{t, t_args};
use irori_ui::wine_installs::{cancel_install, release_key, start_install};

use super::installed::{WineOrigin, kind_label, shorten_home};
use super::ui::{
    PillTone, eid, ellipsis_menu, flat_list_row, muted_xs, pill, pill_with_icon, render_op,
    view_menu_item,
};
use super::{WineManagerView, release_is_default};
use crate::common::plain_tooltip;
use crate::format;

fn default_pill(cx: &App) -> gpui_kit::Div {
    pill_with_icon(
        Icon::new(IconName::Star).xsmall().into_any_element(),
        t("manage.wine.tag.default"),
        PillTone::Accent,
        cx,
    )
}

fn pinned_games_chip(
    id: ElementId,
    selector: String,
    pinned: Vec<(GameId, String)>,
    is_default: bool,
    cx: &App,
) -> Option<AnyElement> {
    if pinned.is_empty() {
        return None;
    }
    let count = pinned.len();
    let label = if count == 1 {
        t("manage.wine.installed.pinned_one")
    } else {
        t_args(
            "manage.wine.installed.pinned_other",
            &[("count", &count.to_string())],
        )
    };
    let primary = cx.theme().primary;
    Some(
        Button::new(id)
            .debug_selector(move || selector.clone())
            .outline()
            .xsmall()
            .rounded_full()
            .icon(Icon::new(IconName::Pin).xsmall().text_color(primary))
            .label(label)
            .dropdown_menu(move |mut menu, _, _| {
                for (game_id, title) in &pinned {
                    let game_id = game_id.clone();
                    menu = menu.item(
                        PopupMenuItem::new(title.clone())
                            .icon(IconName::Gamepad2)
                            .on_click(move |_, _, cx| {
                                irori_ui::navigate(Route::Game(game_id.clone()), cx)
                            }),
                    );
                }
                if is_default {
                    menu = menu
                        .separator()
                        .label(t("manage.wine.installed.default_inherit_note"));
                }
                menu
            })
            .into_any_element(),
    )
}

impl WineManagerView {
    pub(super) fn render_managed_row(
        &self,
        release: &Release,
        default_bin: &str,
        has_rb: bool,
        pinned: Vec<(GameId, String)>,
        first: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = release_key(release);
        let op = self.ops.read(cx).running.get(&key).map(|op| op.snapshot());
        let is_default = release_is_default(release, default_bin);
        let has_update = release.has_update == Some(true);
        let size = if release.disksize > 0 {
            release.disksize
        } else {
            release.downsize
        };
        let meta = [
            format::size(size),
            (!release.date.is_empty()).then(|| irori_ui::dates::localized_date(&release.date)),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");

        let actions: AnyElement = if op.is_some() {
            let k = key.clone();
            Button::new(eid("managed-cancel", &key))
                .small()
                .outline()
                .rounded_full()
                .label(t("manage.wine.cancel"))
                .on_click(move |_, _, cx| cancel_install(&k, cx))
                .into_any_element()
        } else {
            let (view, wine_def, dir, notes) = (
                cx.entity().downgrade(),
                release.installation(),
                release.install_dir.clone().unwrap_or_default(),
                irori_ui::web_url(&release.release_notes_link),
            );
            let (ver_rb, rel_upd, rel_rem) =
                (release.version.clone(), release.clone(), release.clone());
            let dir_rb_menu = release.install_dir.clone();
            let mut bar = h_flex().gap_1().flex_shrink_0().items_center();
            if has_update {
                bar = bar.child(
                    Button::new(eid("managed-upd", &key))
                        .primary()
                        .small()
                        .rounded_full()
                        .icon(IconName::RefreshCw)
                        .label(t("manage.wine.update"))
                        .on_click(move |_, _, cx| {
                            start_install(rel_upd.clone(), false, cx);
                        }),
                );
            }
            bar.child(ellipsis_menu(
                eid("managed-menu", &key),
                move |mut menu, _, _| {
                    let mut has_items = false;
                    if !is_default && let Some(w) = wine_def.clone() {
                        has_items = true;
                        menu = menu.item(view_menu_item(
                            t("manage.wine.action.set_default"),
                            IconName::Star,
                            view.clone(),
                            move |this, win, cx| {
                                this.set_default_wine(w.clone(), win, cx);
                            },
                        ));
                    }
                    if has_rb {
                        has_items = true;
                        let (rb, rb_dir) = (ver_rb.clone(), dir_rb_menu.clone());
                        menu = menu.item(view_menu_item(
                            t("manage.updates.go_back"),
                            IconName::Undo2,
                            view.clone(),
                            move |this, win, cx| {
                                this.confirm_rollback(rb.clone(), rb_dir.clone(), win, cx);
                            },
                        ));
                    }
                    if !dir.is_empty() {
                        has_items = true;
                        let d = dir.clone();
                        menu = menu.item(
                            PopupMenuItem::new(t("manage.wine.open_folder"))
                                .icon(IconName::FolderOpen)
                                .on_click(move |_, _, cx| cx.open_with_system(Path::new(&d))),
                        );
                    }
                    if let Some(url) = notes.clone() {
                        has_items = true;
                        menu = menu.item(
                            PopupMenuItem::new(t("manage.wine.release_notes"))
                                .icon(IconName::ExternalLink)
                                .on_click(move |_, _, cx| cx.open_url(&url)),
                        );
                    }
                    let rem = rel_rem.clone();
                    if has_items {
                        menu = menu.separator();
                    }
                    menu.item(view_menu_item(
                        t("manage.wine.remove"),
                        IconName::Trash,
                        view.clone(),
                        move |this, win, cx| {
                            this.confirm_remove(rem.clone(), win, cx);
                        },
                    ))
                },
            ))
            .into_any_element()
        };

        let head = h_flex()
            .gap_1p5()
            .flex_wrap()
            .items_center()
            .child(
                div()
                    .min_w_0()
                    .text_xs()
                    .font_semibold()
                    .truncate()
                    .child(release.version.clone()),
            )
            .when(is_default, |h| h.child(default_pill(cx)));
        let pinned_chip = pinned_games_chip(
            eid("managed-pinned", &key),
            format!("wine-pinned-{}", release.version),
            pinned,
            is_default,
            cx,
        );
        let meta_row = (pinned_chip.is_some() || !meta.is_empty()).then(|| {
            h_flex()
                .gap_1p5()
                .flex_wrap()
                .items_center()
                .children(pinned_chip)
                .when(!meta.is_empty(), |r| r.child(muted_xs(meta, cx)))
        });
        let left = v_flex()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(head)
            .children(meta_row);
        let sel_ver = release.version.clone();
        flat_list_row(is_default, first, cx)
            .id(eid("managed-row", &key))
            .when(has_rb, |r| {
                r.debug_selector(move || format!("rollback-{sel_ver}"))
            })
            .child(
                h_flex()
                    .w_full()
                    .gap_2p5()
                    .items_center()
                    .child(left)
                    .child(actions),
            )
            .children(op.as_ref().map(|live| render_op(live, cx)))
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)] // Row renderer splits origin/index/data/pinned without allocating a wrapper struct per detected install.
    pub(super) fn render_detected_row(
        &self,
        origin: WineOrigin,
        ix: usize,
        w: &WineInstallation,
        default_bin: &str,
        pinned: Vec<(GameId, String)>,
        first: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mono = cx.theme().mono_font_family.clone();
        let is_default = !default_bin.is_empty() && w.bin == default_bin;
        let reveal = Path::new(&w.bin)
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from(&w.bin));
        let (full_bin, view, wine_def) = (
            SharedString::from(w.bin.clone()),
            cx.entity().downgrade(),
            w.clone(),
        );
        let head = h_flex()
            .gap_1p5()
            .flex_wrap()
            .items_center()
            .child(
                div()
                    .min_w_0()
                    .text_xs()
                    .font_semibold()
                    .truncate()
                    .child(w.name.clone()),
            )
            .when(is_default, |h| h.child(default_pill(cx)))
            .child(pill(kind_label(w.kind).into(), PillTone::Muted, false, cx));
        let pinned_chip = pinned_games_chip(
            eid("sys-pinned", format!("{origin:?}-{ix}")),
            format!("wine-pinned-sys-{ix}"),
            pinned,
            is_default,
            cx,
        );
        let path_el = muted_xs(shorten_home(&w.bin), cx)
            .font_family(mono)
            .id(eid("sys-path", format!("{origin:?}-{ix}")))
            .tooltip(move |win, cx| plain_tooltip(full_bin.clone(), win, cx));
        let menu = ellipsis_menu(
            eid("sys-menu", format!("{origin:?}-{ix}")),
            move |mut menu, _, _| {
                if !is_default {
                    let wine = wine_def.clone();
                    menu = menu.item(view_menu_item(
                        t("manage.wine.action.set_default"),
                        IconName::Star,
                        view.clone(),
                        move |this, win, cx| {
                            this.set_default_wine(wine.clone(), win, cx);
                        },
                    ));
                }
                let rev = reveal.clone();
                menu.item(
                    PopupMenuItem::new(t("manage.wine.open_folder"))
                        .icon(IconName::FolderOpen)
                        .on_click(move |_, _, cx| cx.reveal_path(&rev)),
                )
            },
        );
        flat_list_row(is_default, first, cx)
            .child(
                h_flex()
                    .w_full()
                    .gap_2p5()
                    .items_center()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(head)
                            .child(path_el)
                            .children(pinned_chip),
                    )
                    .child(menu),
            )
            .into_any_element()
    }
}
