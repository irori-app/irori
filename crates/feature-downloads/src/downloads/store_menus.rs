use irori_ui::style::danger_menu_item;
use std::path::{Path, PathBuf};

pub(super) fn folder_url(path: &Path) -> Option<url::Url> {
    url::Url::from_directory_path(path).ok()
}

pub(super) fn folder_action(url: url::Url) -> PopupMenuItem {
    PopupMenuItem::new(t("ui.backups.open_folder_short"))
        .icon(IconName::FolderOpen)
        .on_click(move |_, _, cx| cx.open_url(url.as_str()))
}

pub(super) fn store_folder(kind: &irori_services::DownloadKind) -> Option<PathBuf> {
    match kind {
        irori_services::DownloadKind::Install(req) if req.path.is_absolute() => {
            Some(req.path.clone())
        }
        _ => None,
    }
}
// Actions bound to the store item that opened the menu.
use super::DownloadsView;
use crate::common::backend_op;
use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{AnyElement, Context, IntoElement as _, Styled as _};
use irori_core::GameId;
use irori_ui::{Route, i18n::t, navigate};
impl DownloadsView {
    pub(super) fn store_menu(&self, id: GameId, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity().downgrade();
        let row = self.find_active_store_row(&id);
        let folder = row
            .and_then(|c| store_folder(&c.item.kind))
            .and_then(|p| folder_url(&p));
        let install =
            row.is_some_and(|r| matches!(r.item.kind, irori_services::DownloadKind::Install(_)));
        let btn_id = format!("store-more-{}", id.key());
        Button::new(btn_id)
            .ghost()
            .small()
            .rounded_full()
            .icon(IconName::EllipsisVertical)
            .tooltip(t("manage.downloads.web.more"))
            .dropdown_menu(move |menu, _, _| {
                let game = id.clone();
                let target = id.clone();
                let view = view.clone();
                menu.item(
                    PopupMenuItem::new(t("manage.downloads.game_page"))
                        .icon(IconName::ExternalLink)
                        .on_click(move |_, _, cx| navigate(Route::Game(game.clone()), cx)),
                )
                .when_some(folder.clone(), |m, url| m.item(folder_action(url)))
                .separator()
                .item(
                    PopupMenuItem::new(if install {
                        t("manage.downloads.web.cancel_keep")
                    } else {
                        t("manage.downloads.stop_update.stop")
                    })
                    .icon(IconName::Ban)
                    .on_click({
                        let view = view.clone();
                        let target = target.clone();
                        move |_, _, cx| {
                            if view.upgrade().is_some_and(|v| {
                                v.read(cx).find_active_store_row(&target).is_some_and(|c| {
                                    matches!(c.item.kind, irori_services::DownloadKind::Install(_))
                                        == install
                                })
                            }) {
                                let id = target.clone();
                                backend_op(cx, move |b| b.cancel_download(&id, true));
                            }
                        }
                    }),
                )
                .when(install, |menu| {
                    menu.item(
                        danger_menu_item(
                            t("manage.downloads.web.cancel_delete"),
                            IconName::Trash,
                            false,
                        )
                        .on_click(move |_, window, cx| {
                            if let Some(view) = view.upgrade() {
                                view.update(cx, |this, cx| {
                                    if this.find_active_store_row(&target).is_some_and(|c| {
                                        matches!(
                                            c.item.kind,
                                            irori_services::DownloadKind::Install(_)
                                        )
                                    }) {
                                        this.confirm_cancel_for(&target, window, cx)
                                    }
                                });
                            }
                        }),
                    )
                })
            })
            .into_any_element()
    }

    pub(super) fn waiting_menu(
        &self,
        prioritize_id: GameId,
        remove_id: GameId,
        slots_full: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let view = cx.entity().downgrade();
        let btn_id = format!("waiting-actions-{}", prioritize_id.key());
        let promote_label = if slots_full {
            t("manage.downloads.queue.move_to_top")
        } else {
            t("manage.downloads.queue.download_now")
        };
        let promote_icon = if slots_full {
            IconName::ArrowUp
        } else {
            IconName::Play
        };
        Button::new(btn_id)
            .ghost()
            .small()
            .rounded_full()
            .icon(IconName::EllipsisVertical)
            .tooltip(t("manage.downloads.web.more"))
            .dropdown_menu(move |menu, _, _| {
                let start = prioritize_id.clone();
                let remove = remove_id.clone();
                let view = view.clone();
                menu.item(
                    PopupMenuItem::new(promote_label.clone())
                        .icon(promote_icon)
                        .on_click(move |_, _, cx| {
                            let id = start.clone();
                            backend_op(cx, move |b| b.prioritize_download(&id));
                        }),
                )
                .separator()
                .item(
                    PopupMenuItem::new(t("manage.downloads.queue.remove"))
                        .icon(IconName::X)
                        .on_click(move |_, window, cx| {
                            if let Some(v) = view.upgrade() {
                                v.update(cx, |this, cx| this.remove_item(&remove, window, cx));
                            }
                        }),
                )
            })
            .into_any_element()
    }
}

pub(super) fn folder_controls(path: PathBuf, expanded: bool) -> impl gpui_kit::IntoElement {
    use gpui_kit::component::h_flex;
    use gpui_kit::{ClipboardItem, ParentElement as _};
    let url = folder_url(&path);
    let label = path.display().to_string();
    h_flex()
        .min_w_0()
        .gap_1()
        .items_center()
        .when(expanded, |row| {
            row.child(
                gpui_kit::div()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .child(label.clone()),
            )
        })
        .when_some(url, |row, url| {
            row.child(
                Button::new("open-destination")
                    .ghost()
                    .small()
                    .icon(IconName::FolderOpen)
                    .tooltip(t("ui.backups.open_folder_short"))
                    .on_click(move |_, _, cx| cx.open_url(url.as_str())),
            )
        })
        .child(
            Button::new("copy-destination")
                .ghost()
                .small()
                .icon(IconName::Copy)
                .tooltip(t("game.recomp.first_run.copy_path"))
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(label.clone()))
                }),
        )
}
