//! Full 10-foot Uninstall Sheet with real `RemoveArgs` options, Emulation ROM
//! protection, and external client uninstall (`ClientAction::Uninstall`).

use gpui_kit::assets::IconName;
use gpui_kit::component::{StyledExt as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, IntoElement, ParentElement as _, Role, Styled as _, Window, div,
};
use irori_core::{GameId, RemoveArgs, Runner};
use irori_ui::i18n::{t, t_args};

use super::row_helpers::bp_centered_overlay;
use super::tab_rail::bp_sheet_box;
use super::{BigPictureView, Colors, Overlay};
use crate::layout::Metrics;
use irori_ui::gamepad::GamepadInput;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UninstallOption {
    DeleteFiles,
    RemovePrefix,
    RemoveSettings,
    RemoveUserData,
}

impl UninstallOption {
    fn flag(self, opts: &mut RemoveArgs) -> &mut bool {
        match self {
            Self::DeleteFiles => &mut opts.delete_files,
            Self::RemovePrefix => &mut opts.remove_prefix,
            Self::RemoveSettings => &mut opts.remove_settings,
            Self::RemoveUserData => &mut opts.remove_user_data,
        }
    }

    fn meta(self, opts: RemoveArgs) -> (&'static str, IconName, bool, &'static str) {
        match self {
            Self::DeleteFiles => (
                "bp-uninst-files",
                IconName::Trash,
                opts.delete_files,
                "bigpicture.uninstall.opt_files",
            ),
            Self::RemovePrefix => (
                "bp-uninst-prefix",
                IconName::Wine,
                opts.remove_prefix,
                "bigpicture.uninstall.opt_prefix",
            ),
            Self::RemoveSettings => (
                "bp-uninst-settings",
                IconName::SlidersHorizontal,
                opts.remove_settings,
                "bigpicture.uninstall.opt_settings",
            ),
            Self::RemoveUserData => (
                "bp-uninst-userdata",
                IconName::DatabaseBackup,
                opts.remove_user_data,
                "bigpicture.uninstall.opt_userdata",
            ),
        }
    }
}

impl BigPictureView {
    pub(crate) fn open_uninstall_sheet(&mut self, id: GameId, cx: &mut Context<Self>) {
        self.uninstall_opts = RemoveArgs {
            delete_files: !irori_ui_bigpicture::desktop_apps::is_non_destructive_game(&id, cx),
            ..Default::default()
        };
        self.overlay = Some(Overlay::Uninstall { id, choice: 0 });
        cx.notify();
    }

    pub(crate) fn uninstall_options_for(&self, id: &GameId, cx: &App) -> Vec<UninstallOption> {
        if !irori_ui::backend(cx).store_manages_installs(&id.runner)
            || id.runner == Runner::Emulation
        {
            return Vec::new();
        }
        let keep = irori_ui_bigpicture::desktop_apps::is_non_destructive_game(id, cx);
        let mut opts = if keep {
            Vec::new()
        } else {
            vec![UninstallOption::DeleteFiles]
        };
        if cfg!(not(windows)) && id.runner != Runner::Recomp && !keep {
            opts.push(UninstallOption::RemovePrefix);
        }
        opts.push(UninstallOption::RemoveSettings);
        if id.runner == Runner::Recomp {
            opts.push(UninstallOption::RemoveUserData);
        }
        opts
    }

    pub(crate) fn uninstall_sheet_input(
        &mut self,
        id: GameId,
        choice: usize,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let opts = self.uninstall_options_for(&id, cx);
        let total = 2 + opts.len();
        match input {
            GamepadInput::Left | GamepadInput::Right if choice < 2 => {
                self.overlay = Some(Overlay::Uninstall {
                    id,
                    choice: 1 - choice,
                });
            }
            GamepadInput::Left | GamepadInput::Right => {
                if let Some(&opt) = opts.get(choice - 2) {
                    self.toggle_uninstall_opt(opt);
                }
            }
            GamepadInput::Up | GamepadInput::Down => {
                let next = if input == GamepadInput::Up {
                    choice.checked_sub(1).unwrap_or(total.saturating_sub(1))
                } else {
                    (choice + 1) % total
                };
                self.overlay = Some(Overlay::Uninstall { id, choice: next });
            }
            GamepadInput::Confirm | GamepadInput::Alt => {
                if choice == 0 {
                    self.overlay = None;
                } else if choice == 1 {
                    self.overlay = None;
                    self.uninstall(id, window, cx);
                } else if let Some(&opt) = opts.get(choice - 2) {
                    self.toggle_uninstall_opt(opt);
                }
            }
            GamepadInput::Back | GamepadInput::Menu => self.overlay = None,
            _ => {}
        }
    }

    fn toggle_uninstall_opt(&mut self, opt: UninstallOption) {
        let flag = opt.flag(&mut self.uninstall_opts);
        *flag = !*flag;
    }

    pub(crate) fn render_uninstall_sheet(
        &self,
        id: GameId,
        choice: usize,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let title = self.game_title_or_id(&id);
        let loading = self.pending.contains(&id);
        let managed = irori_ui::backend(cx).store_manages_installs(&id.runner);
        let opts = self.uninstall_options_for(&id, cx);

        let desc = if crate::model::is_romm_game(&id) {
            t("bigpicture.uninstall.romm_description")
        } else if id.runner == Runner::Emulation {
            t("bigpicture.uninstall.emulation_note")
        } else if irori_ui_bigpicture::desktop_apps::is_desktop_entry_game(&id, cx) {
            t("bigpicture.uninstall.desktop_app_note")
        } else if !managed {
            t_args(
                "bigpicture.uninstall.external_note",
                &[("store", crate::text::store_name(id.runner.clone()).as_ref())],
            )
        } else {
            t("bigpicture.uninstall.description")
        };

        let opt_rows: Vec<AnyElement> = opts
            .into_iter()
            .enumerate()
            .map(|(i, opt)| {
                let row_ix = 2 + i;
                let (row_id, icon, on, key) = opt.meta(self.uninstall_opts);
                let val = t(if on {
                    "bigpicture.toggle.on"
                } else {
                    "bigpicture.toggle.off"
                });
                let id_clone = id.clone();
                Self::simple_row(
                    row_id.into(),
                    icon,
                    t_args(key, &[("value", val.as_str())]),
                    choice == row_ix,
                    c,
                    move |this, _, cx| {
                        this.toggle_uninstall_opt(opt);
                        this.overlay = Some(Overlay::Uninstall {
                            id: id_clone.clone(),
                            choice: row_ix,
                        });
                        cx.notify();
                    },
                    cx,
                )
            })
            .collect();

        let confirm_id = id.clone();
        let heading = t_args("bigpicture.uninstall.title", &[("title", title.as_str())]);
        let dialog = bp_sheet_box(
            "bp-uninstall",
            Role::AlertDialog,
            heading.clone(),
            38.0,
            m.width - 2.0 * m.gutter,
            c,
        )
        .p_7()
        .gap_5()
        .child(
            v_flex()
                .gap_2()
                .child(div().text_2xl().font_bold().line_clamp(2).child(heading))
                .child(div().text_base().text_color(c.muted_foreground).child(desc)),
        )
        .when(!opt_rows.is_empty(), |d| {
            d.child(v_flex().w_full().gap_1p5().children(opt_rows))
        })
        .child(Self::confirm_buttons(
            "bp-uninstall",
            (t("bigpicture.uninstall.confirm"), IconName::Trash, loading),
            choice,
            c,
            move |this, window, cx| {
                this.overlay = None;
                this.uninstall(confirm_id.clone(), window, cx);
            },
            cx,
        ));

        bp_centered_overlay("bp-uninstall-in", dialog.into_any_element())
    }
}
