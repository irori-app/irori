//! Inspect a scanned prefix without changing its ownership. Backups still go
//! through the existing dialogs and tools stay scoped to the selected game.
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::{Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _, Window, div, rems,
};
use irori_services::prefixes::PrefixEntry;
use irori_ui::components::{
    ModalShellSpec, PillTone, close_modal_button, modal_footer, open_modal_shell,
};
use irori_ui::i18n::t;
use irori_ui::style::max_h_scroll;
use irori_ui::{Route, UiColors, navigate, prefix_backup};

use super::ui::eid;

#[derive(Clone, Copy)]
enum Action {
    Snapshots,
    Backup,
    Restore,
}

impl Action {
    fn show(self, entry: &PrefixEntry, window: &mut Window, cx: &mut App) {
        let path = entry.path.clone();
        let name = Some(entry.name());
        window.close_dialog(cx);
        window.defer(cx, move |w, cx| match self {
            Self::Snapshots => prefix_backup::open_prefix_snapshots_dialog(path, name, w, cx),
            Self::Backup => prefix_backup::open_backup_prefix_dialog(path, name, w, cx),
            Self::Restore => prefix_backup::open_restore_prefix_picker(Some(path), None, w, cx),
        });
    }
}

pub(super) fn open(entry: PrefixEntry, window: &mut Window, cx: &mut App) {
    let spec = ModalShellSpec {
        icon: Some((IconName::Folder, PillTone::Primary)),
        ..ModalShellSpec::new(entry.name().into(), 34.)
    };
    let entry = Rc::new(entry);
    open_modal_shell(
        spec,
        Rc::new(move |_, cx| {
            let c = UiColors::of(cx);
            let folder = entry.path.clone();
            let operations = [
                (
                    Action::Snapshots,
                    "prefix-details-snapshots",
                    IconName::Clock,
                    "manage.wine.prefixes.snapshots_inline",
                ),
                (
                    Action::Backup,
                    "prefix-details-backup",
                    IconName::FileArchive,
                    "manage.wine.prefixes.backup",
                ),
                (
                    Action::Restore,
                    "prefix-details-restore",
                    IconName::ArchiveRestore,
                    "manage.wine.prefixes.restore",
                ),
            ];
            let buttons = operations.map(|(action, id, icon, label)| {
                let entry = entry.clone();
                Button::new(id)
                    .debug_selector(move || id.into())
                    .small()
                    .outline()
                    .icon(icon)
                    .label(t(label))
                    .on_click(move |_, w, cx| action.show(&entry, w, cx))
            });
            let games = entry.games.iter().enumerate().map(|(index, (id, title))| {
                let id = id.clone();
                h_flex()
                    .gap_2()
                    .w_full()
                    .items_center()
                    .child(div().flex_1().min_w_0().text_sm().child(title.clone()))
                    .child(
                        Button::new(eid("prefix-details-game", index))
                            .debug_selector(move || format!("prefix-details-game-{index}"))
                            .small()
                            .outline()
                            .icon(IconName::Settings)
                            .label(t("manage.wine.prefixes.game_settings"))
                            .on_click(move |_, w, cx| {
                                w.close_dialog(cx);
                                navigate(Route::GameSettings(id.clone(), "wine".into()), cx);
                            }),
                    )
            });
            v_flex()
                .w_full()
                .gap_3()
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .flex_1()
                                .min_w_0()
                                .text_color(c.muted)
                                .child(folder.display().to_string()),
                        )
                        .child(
                            Button::new("prefix-details-open")
                                .small()
                                .outline()
                                .icon(IconName::FolderOpen)
                                .label(t("manage.wine.prefixes.open_folder"))
                                .on_click(move |_, _, cx| cx.open_with_system(&folder)),
                        ),
                )
                .child(h_flex().w_full().gap_2().flex_wrap().children(buttons))
                .when(!entry.games.is_empty(), |body| {
                    body.child(
                        div()
                            .debug_selector(|| "prefix-details-protected".into())
                            .text_sm()
                            .text_color(c.warn_fg)
                            .child(t("manage.wine.prefixes.linked")),
                    )
                    .child(max_h_scroll(
                        "prefix-details-games",
                        rems(10.),
                        v_flex().gap_2().children(games),
                    ))
                })
                .into_any_element()
        }),
        Some(Rc::new(|_, cx| {
            modal_footer(
                None,
                vec![close_modal_button(
                    "prefix-details-close",
                    t("manage.hub.close"),
                )],
                cx,
            )
        })),
        window,
        cx,
    );
}
