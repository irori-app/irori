//! Inline console selector and async rescanning for `AddFolderDialog` when
//! ambiguous disc images (`.iso`, `.chd`, `.bin`, `.cue`, `.rvz`, `.cso`) are
//! found in a folder without a console name or across dropped files.

use gpui_kit::assets::IconName;
use gpui_kit::component::select::{SearchableVec, Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Styled as _, Window, div, rems,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;

use super::AddFolderDialog;

#[derive(Debug, Clone)]
pub(super) struct FolderConsoleChoice {
    pub(super) id: String,
    pub(super) title: SharedString,
}

impl SelectItem for FolderConsoleChoice {
    type Value = String;
    fn title(&self) -> SharedString {
        self.title.clone()
    }
    fn value(&self) -> &String {
        &self.id
    }
}

pub(super) type FolderSystemSelect = SelectState<SearchableVec<FolderConsoleChoice>>;

fn console_choices() -> SearchableVec<FolderConsoleChoice> {
    let mut items: Vec<FolderConsoleChoice> = irori_engines::systems::all()
        .iter()
        .map(|s| FolderConsoleChoice {
            id: s.id.clone(),
            title: SharedString::from(if s.short.eq_ignore_ascii_case(&s.name) {
                s.name.clone()
            } else {
                format!("{} ({})", s.name, s.short)
            }),
        })
        .collect();
    irori_core::util::sort_by_key(&mut items, |c| c.title.to_lowercase());
    SearchableVec::new(items)
}

impl AddFolderDialog {
    pub(super) fn ensure_system_select(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<FolderSystemSelect> {
        if let Some(select) = &self.system_select {
            return select.clone();
        }
        let select =
            cx.new(|cx| SelectState::new(console_choices(), None, window, cx).searchable(true));
        let sub = cx.subscribe_in(
            &select,
            window,
            |this, _, event: &SelectEvent<SearchableVec<FolderConsoleChoice>>, window, cx| {
                if let SelectEvent::Confirm(Some(sys_id)) = event {
                    this.rescan_with_system(sys_id.clone(), window, cx);
                }
            },
        );
        self.system_select = Some(select.clone());
        self._system_sub = Some(sub);
        select
    }

    pub(super) fn rescan_with_system(
        &mut self,
        system_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.adding || self.rescanning {
            return;
        }
        let Some(emulation) = crate::emulation_store(cx) else {
            return;
        };
        self.forced_system = Some(system_id.clone());
        self.rescanning = true;
        cx.notify();

        let folder = self.folder.clone();
        let dropped_files = self.dropped_files.clone();
        let b = irori_ui::backend(cx);
        let scan = b.spawn_blocking(move || match dropped_files {
            Some(files) => emulation.scan_files_preview_report_for_system(&files, Some(&system_id)),
            None => emulation.scan_folder_preview_report_for_system(&folder, Some(&system_id)),
        });
        let task = irori_ui::run(cx, async move {
            let (found_roms, unrecognized) = scan.await?;
            let plan = if found_roms.is_empty() {
                Vec::new()
            } else {
                super::plan::inspect(&b, &found_roms).await
            };
            Ok((found_roms, unrecognized, plan))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            if let Err(err) = this.update_in(cx, |this, window, cx| {
                this.rescanning = false;
                match result {
                    Ok((found_roms, unrecognized, plan)) => {
                        this.apply_rescanned_roms(found_roms, unrecognized, plan, cx);
                    }
                    Err(e) => {
                        irori_ui::toast::notify_error(t("library.folder.title"), &e, window, cx);
                    }
                }
                cx.notify();
            }) {
                tracing::debug!("add-folder dialog closed before console rescan finished: {err:#}");
            }
        })
        .detach();
    }

    pub(super) fn render_console_picker(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.unrecognized_roms == 0 && self.forced_system.is_none() {
            return None;
        }
        let c = UiColors::of(cx);
        let select = self.ensure_system_select(window, cx);
        let message: SharedString = if self.unrecognized_roms == 1 {
            t("library.folder.unrecognized_roms_pick_one")
        } else if self.unrecognized_roms > 1 {
            t_args(
                "library.folder.unrecognized_roms_pick_other",
                &[("count", &self.unrecognized_roms.to_string())],
            )
        } else {
            t("library.folder.console_override_active")
        };

        let mut row = h_flex().w_full().items_center().gap_2().child(
            div()
                .flex_1()
                .min_w_0()
                .debug_selector(|| "folder-console-select".into())
                .child(
                    Select::new(&select)
                        .small()
                        .disabled(self.adding || self.rescanning)
                        .placeholder(t("library.folder.choose_console")),
                ),
        );
        if self.rescanning {
            row = row.child(Spinner::new().xsmall());
        }

        Some(
            v_flex()
                .id("folder-console-picker-banner")
                .debug_selector(|| "folder-console-picker-banner".into())
                .w_full()
                .gap_2()
                .px_3()
                .py_2p5()
                .rounded(rems(0.75))
                .bg(c.secondary.opacity(0.4))
                .border_1()
                .border_color(c.hairline)
                .child(
                    h_flex()
                        .items_start()
                        .gap_2()
                        .text_xs()
                        .text_color(c.muted)
                        .child(
                            Icon::new(IconName::Gamepad2)
                                .xsmall()
                                .mt_0p5()
                                .flex_shrink_0(),
                        )
                        .child(div().flex_1().min_w_0().child(message)),
                )
                .child(row)
                .into_any_element(),
        )
    }
}
