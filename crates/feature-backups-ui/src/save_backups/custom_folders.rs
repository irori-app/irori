//! Per-game custom save folder list and native folder picker for
//! [`SaveBackupsPanel`].

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    PathPromptOptions, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    rems,
};
use irori_services_backups::ludusavi::MAX_CUSTOM_SAVE_PATHS;
use irori_services_backups::{BackupsServiceExt as _, CustomSaveFolder, GameBackups};

use irori_ui::i18n::t;
use irori_ui::state::{backend, run_infallible};
use irori_ui::style::{ICON_CONTRAST, KeyboardFocusable as _, legible};
use irori_ui::surface::hairline_color;
use irori_ui::tooltip::plain as plain_tooltip;

use super::render::{CAPSULE_RADIUS, info_tip_cluster, neutral_capsule_tag};
use super::{SaveBackupsPanel, open_folder};

impl SaveBackupsPanel {
    /// Prompt the user to select one or more custom save folders for this game
    /// and persist each valid folder off the UI thread.
    pub(super) fn pick_custom_folders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some(t("ui.backups.choose_save_folder")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            if paths.is_empty() {
                return;
            }
            let started = this.update(cx, |this, cx| {
                this.adding_folder = true;
                cx.notify();
                (backend(cx), this.id.clone())
            });
            let Ok((b, id)) = started else {
                return;
            };
            let task = this.update(cx, |_, cx| {
                run_infallible(cx, async move {
                    let mut errors = Vec::new();
                    for path in paths {
                        if let Err(e) = b.add_custom_save_path(&id, path).await {
                            errors.push(format!("{e:#}"));
                        }
                    }
                    errors
                })
            });
            let Ok(task) = task else {
                return;
            };
            let errors = task.await.unwrap_or_default();
            if let Err(e) = this.update_in(cx, |this, window, cx| {
                this.adding_folder = false;
                for err in errors {
                    window.push_notification(
                        Notification::error(err).title(t("ui.backups.add_folder_failed")),
                        cx,
                    );
                }
                this.reload(window, cx);
                cx.notify();
            }) {
                tracing::debug!("save backups panel dropped while adding custom folder: {e:#}");
            }
        })
        .detach();
    }

    /// Remove a custom save folder from this game and reload the panel.
    pub(super) fn remove_custom_folder(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_busy() {
            return;
        }
        if let Err(e) = backend(cx).remove_custom_save_path(&self.id, &path) {
            window.push_notification(
                Notification::error(format!("{e:#}")).title(t("ui.backups.remove_folder_failed")),
                cx,
            );
            return;
        }
        self.reload(window, cx);
        cx.notify();
    }

    /// Render the compact custom save folders bar and configured folder rows.
    pub(super) fn render_custom_folders(
        &self,
        backups: &GameBackups,
        panel: Entity<Self>,
        cx: &App,
    ) -> AnyElement {
        let theme = cx.theme();
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let mono = theme.mono_font_family.clone();
        let warn_fg = legible(
            theme.warning,
            &[theme.secondary, theme.background],
            ICON_CONTRAST,
            cx,
        );
        let busy = self.is_busy();
        let count = backups.custom_save_paths.len();
        let at_limit = count >= MAX_CUSTOM_SAVE_PATHS;
        let pad_x = if self.embedded { rems(1.0) } else { rems(0.0) };

        let add_panel = panel.clone();
        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .min_w_0()
                    .child(info_tip_cluster(
                        "ludusavi-custom-folders",
                        t("ui.backups.custom_folders"),
                        t("ui.backups.custom_folders_help"),
                        true,
                        cx,
                    ))
                    .when(count > 0, |row| {
                        row.child(neutral_capsule_tag(count.to_string().into(), cx))
                    }),
            )
            .child(
                Button::new("ludusavi-add-custom-folder")
                    .outline()
                    .xsmall()
                    .rounded(CAPSULE_RADIUS)
                    .flex_shrink_0()
                    .icon(IconName::FolderPlus)
                    .label(t("ui.backups.add_folder"))
                    .loading(self.adding_folder)
                    .disabled(busy || at_limit)
                    .on_click(move |_, window, cx| {
                        add_panel.update(cx, |this, cx| this.pick_custom_folders(window, cx));
                    }),
            );

        let style = FolderRowStyle {
            fg,
            muted,
            warn_fg,
            mono,
            busy,
        };
        let rows = (!backups.custom_save_paths.is_empty()).then(|| {
            v_flex().w_full().gap_1().children(
                backups
                    .custom_save_paths
                    .iter()
                    .enumerate()
                    .map(|(i, item)| render_custom_folder_row(i, item, panel.clone(), &style, cx)),
            )
        });

        v_flex()
            .w_full()
            .px(pad_x)
            .py_2p5()
            .gap_2()
            .border_t_1()
            .border_color(hairline_color(cx))
            .child(header)
            .children(rows)
            .into_any_element()
    }
}

struct FolderRowStyle {
    fg: gpui_kit::Hsla,
    muted: gpui_kit::Hsla,
    warn_fg: gpui_kit::Hsla,
    mono: SharedString,
    busy: bool,
}

fn render_custom_folder_row(
    i: usize,
    item: &CustomSaveFolder,
    panel: Entity<SaveBackupsPanel>,
    style: &FolderRowStyle,
    cx: &App,
) -> gpui_kit::Div {
    let full: SharedString = item.path.display().to_string().into();
    let open_tip: SharedString = if item.exists {
        format!("{}\n{full}", t("ui.backups.open_folder_short")).into()
    } else {
        format!("{}\n{full}", t("ui.backups.folder_missing")).into()
    };
    let open_path = item.path.clone();
    let remove_path = item.path.clone();
    let fg = style.fg;
    let icon = if item.exists {
        Icon::new(IconName::FolderOpen)
            .xsmall()
            .flex_shrink_0()
            .text_color(style.muted)
    } else {
        Icon::new(IconName::TriangleAlert)
            .xsmall()
            .flex_shrink_0()
            .text_color(style.warn_fg)
    };
    h_flex()
        .w_full()
        .min_w_0()
        .items_center()
        .gap_1()
        .child(
            h_flex()
                .id(("ludusavi-custom-folder", i))
                .keyboard_focusable(cx)
                .cursor_pointer()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_1p5()
                .text_xs()
                .text_color(if item.exists {
                    style.muted
                } else {
                    style.warn_fg
                })
                .font_family(style.mono.clone())
                .hover(move |s| s.text_color(fg).underline())
                .tooltip(move |window, cx| plain_tooltip(open_tip.clone(), window, cx))
                .on_click(move |_, window, cx| {
                    open_folder(open_path.clone(), window, cx);
                })
                .child(icon)
                .child(div().min_w_0().truncate().child(full)),
        )
        .child(
            Button::new(("ludusavi-remove-custom-folder", i))
                .ghost()
                .xsmall()
                .compact()
                .rounded(CAPSULE_RADIUS)
                .flex_shrink_0()
                .icon(IconName::X)
                .accessibility_label(t("ui.backups.remove_folder"))
                .tooltip(t("ui.backups.remove_folder"))
                .disabled(style.busy)
                .on_click(move |_, window, cx| {
                    panel.update(cx, |this, cx| {
                        this.remove_custom_folder(remove_path.clone(), window, cx);
                    });
                }),
        )
}
