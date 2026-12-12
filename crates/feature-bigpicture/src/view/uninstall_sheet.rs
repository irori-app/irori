//! Full 10-foot Uninstall Sheet with real `RemoveArgs` options, Emulation ROM
//! protection, and external client uninstall (`ClientAction::Uninstall`).

use gpui_kit::assets::IconName;
use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_core::{GameId, RemoveArgs, Runner};
use irori_ui::i18n::{t, t_args};
use irori_ui::motion::fade_in;

use super::{BigPictureView, Colors, Overlay};
use crate::gamepad::GamepadInput;
use crate::layout::Metrics;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UninstallOption {
    DeleteFiles,
    RemovePrefix,
    RemoveSettings,
    RemoveUserData,
}

impl BigPictureView {
    pub(crate) fn open_uninstall_sheet(&mut self, id: GameId, cx: &mut Context<Self>) {
        let is_emulation = id.runner == Runner::Emulation;
        self.uninstall_opts = RemoveArgs {
            delete_files: !is_emulation,
            remove_prefix: false,
            remove_settings: false,
            remove_user_data: false,
        };
        self.overlay = Some(Overlay::Uninstall { id, choice: 0 });
        cx.notify();
    }

    pub(crate) fn uninstall_options_for(&self, id: &GameId, cx: &App) -> Vec<UninstallOption> {
        let managed = irori_ui::backend(cx).store_manages_installs(id.runner);
        if !managed || id.runner == Runner::Emulation {
            return Vec::new();
        }
        let mut opts = vec![UninstallOption::DeleteFiles];
        if cfg!(not(windows)) && id.runner != Runner::Recomp {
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
            GamepadInput::Up => {
                let next = if choice == 0 {
                    total.saturating_sub(1)
                } else {
                    choice - 1
                };
                self.overlay = Some(Overlay::Uninstall { id, choice: next });
            }
            GamepadInput::Down => {
                let next = (choice + 1) % total;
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
        match opt {
            UninstallOption::DeleteFiles => {
                self.uninstall_opts.delete_files = !self.uninstall_opts.delete_files;
            }
            UninstallOption::RemovePrefix => {
                self.uninstall_opts.remove_prefix = !self.uninstall_opts.remove_prefix;
            }
            UninstallOption::RemoveSettings => {
                self.uninstall_opts.remove_settings = !self.uninstall_opts.remove_settings;
            }
            UninstallOption::RemoveUserData => {
                self.uninstall_opts.remove_user_data = !self.uninstall_opts.remove_user_data;
            }
        }
    }

    pub(crate) fn render_uninstall_sheet(
        &self,
        id: GameId,
        choice: usize,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let title = self
            .find_game(&id)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| id.app_name.to_string());
        let loading = self.pending.contains(&id);
        let managed = irori_ui::backend(cx).store_manages_installs(id.runner);
        let is_emulation = id.runner == Runner::Emulation;
        let opts = self.uninstall_options_for(&id, cx);

        let desc = if crate::model::is_romm_game(&id) {
            t("bigpicture.uninstall.romm_description")
        } else if is_emulation {
            t("bigpicture.uninstall.emulation_note")
        } else if !managed {
            t_args(
                "bigpicture.uninstall.external_note",
                &[("store", crate::text::store_name(id.runner).as_ref())],
            )
        } else {
            t("bigpicture.uninstall.description")
        };

        let on_off = |on: bool| {
            t(if on {
                "bigpicture.toggle.on"
            } else {
                "bigpicture.toggle.off"
            })
        };

        let opt_rows: Vec<AnyElement> = opts
            .into_iter()
            .enumerate()
            .map(|(i, opt)| {
                let row_ix = 2 + i;
                let (row_id, icon, val, key) = match opt {
                    UninstallOption::DeleteFiles => (
                        "bp-uninst-files",
                        IconName::Trash,
                        on_off(self.uninstall_opts.delete_files),
                        "bigpicture.uninstall.opt_files",
                    ),
                    UninstallOption::RemovePrefix => (
                        "bp-uninst-prefix",
                        IconName::Wine,
                        on_off(self.uninstall_opts.remove_prefix),
                        "bigpicture.uninstall.opt_prefix",
                    ),
                    UninstallOption::RemoveSettings => (
                        "bp-uninst-settings",
                        IconName::SlidersHorizontal,
                        on_off(self.uninstall_opts.remove_settings),
                        "bigpicture.uninstall.opt_settings",
                    ),
                    UninstallOption::RemoveUserData => (
                        "bp-uninst-userdata",
                        IconName::DatabaseBackup,
                        on_off(self.uninstall_opts.remove_user_data),
                        "bigpicture.uninstall.opt_userdata",
                    ),
                };
                let label = t_args(key, &[("value", val.as_str())]);
                let id_clone = id.clone();
                Self::overlay_row(
                    SharedString::from(row_id),
                    icon,
                    label,
                    choice == row_ix,
                    false,
                    false,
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
        let buttons = h_flex()
            .gap_3()
            .child(div().flex_1().child(Self::overlay_row(
                "bp-uninstall-cancel".into(),
                IconName::X,
                t("bigpicture.uninstall.cancel"),
                choice == 0,
                false,
                false,
                c,
                |this, _, cx| {
                    this.overlay = None;
                    cx.notify();
                },
                cx,
            )))
            .child(div().flex_1().child(Self::overlay_row(
                "bp-uninstall-confirm".into(),
                IconName::Trash,
                t("bigpicture.uninstall.confirm"),
                choice == 1,
                true,
                loading,
                c,
                move |this, window, cx| {
                    this.overlay = None;
                    this.uninstall(confirm_id.clone(), window, cx);
                },
                cx,
            )));

        let heading = t_args("bigpicture.uninstall.title", &[("title", title.as_str())]);
        let dialog = v_flex()
            .id("bp-uninstall")
            .role(Role::AlertDialog)
            .aria_label(heading.clone())
            .w(rems(38.0))
            .max_w(rems(m.width - 2.0 * m.gutter))
            .p_7()
            .gap_5()
            .rounded(c.radius_lg)
            .bg(c.popover)
            .border_1()
            .border_color(c.border)
            .shadow_lg()
            .child(
                v_flex()
                    .gap_2()
                    .child(div().text_2xl().font_bold().line_clamp(2).child(heading))
                    .child(div().text_base().text_color(c.muted_foreground).child(desc)),
            )
            .when(!opt_rows.is_empty(), |d| {
                d.child(v_flex().w_full().gap_1p5().children(opt_rows))
            })
            .child(buttons);

        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(fade_in("bp-uninstall-in", dialog))
            .into_any_element()
    }
}
