//! Offering a newer version of an installed modlist.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{App, Context, ElementId, Window};
use irori_mods::wabbajack::Modlist;
use irori_services_mods::ModsServiceExt as _;
use irori_ui::backend;
use irori_ui::components::{CAPSULE_RADIUS, ConfirmModalSpec, open_confirm_modal};
use irori_ui::i18n::{t, t_args};

use super::WabbajackView;

/// The green button of an update.
pub(crate) fn button(id: impl Into<ElementId>) -> Button {
    Button::new(id)
        .success()
        .rounded(CAPSULE_RADIUS)
        .icon(IconName::Download)
        .label(t("game.mods.update_button"))
}

/// Ask before installing over a list: its folder is brought to the new
/// version, so the user's own changes there can be lost.
pub(crate) fn confirm(
    title: &str,
    folder: &Path,
    on_ok: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let spec = ConfirmModalSpec::new(
        "wj-update-confirm",
        IconName::Download,
        t_args("game.mods.wj_update_title", &[("name", title)]),
        t_args(
            "game.mods.wj_update_desc",
            &[("path", &folder.display().to_string())],
        ),
        t("game.common.cancel"),
        t("game.mods.update_button"),
    )
    .danger(true);
    open_confirm_modal(spec, Rc::new(on_ok), window, cx);
}

impl WabbajackView {
    /// The folder holding an older version of `list`.
    pub(super) fn outdated_folder(&self, list: &Modlist) -> Option<PathBuf> {
        let found = self.installed.iter().find(|l| l.outdated(list))?;
        Some(found.folder.clone())
    }

    pub(super) fn confirm_update(
        &mut self,
        list: Modlist,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity();
        let (title, shown) = (list.title.clone(), folder.clone());
        confirm(
            &title,
            &shown,
            move |window, cx| {
                this.update(cx, |this, cx| {
                    this.update_list(list.clone(), folder.clone(), window, cx);
                });
            },
            window,
            cx,
        );
    }

    pub(super) fn update_list(
        &mut self,
        list: Modlist,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (b, game) = (backend(cx), self.game.clone());
        let task = irori_ui::run(
            cx,
            async move { b.update_wabbajack(game, list, folder).await },
        );
        self.follow_start(task, window, cx);
    }
}
