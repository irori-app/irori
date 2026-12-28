//! Shared Mod Tools modal and post-run output banner used by Game Page,
//! Game Settings, and `Stores > Mods`.

mod render;

use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::InputState;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, WindowExt as _, h_flex};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, InteractiveElement as _,
    IntoElement as _, ParentElement as _, PathPromptOptions, SharedString, Styled as _, Window,
    div,
};
use irori_core::{Event, GameId};
use irori_services_mods::ModsServiceExt as _;
use irori_services_mods::{ModTool, ModToolPrefixStatus, ModToolPreset, ModsView};

use irori_ui::components::{CAPSULE_RADIUS, PillTone, clamped_modal_width, modal_title_with_icon};
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, run};

/// Open the shared Mod Tools modal for `game_id`.
pub fn open_mod_tools_modal(
    game_id: GameId,
    game_title: String,
    window: &mut Window,
    cx: &mut App,
) {
    let modal = cx.new(|cx| ModToolsModal::new(game_id, game_title, window, cx));
    let width = clamped_modal_width(38.0, window);
    irori_ui::components::open_dialog(window, cx, move |dialog, _, cx| {
        let title = modal_title_with_icon(
            IconName::Wrench,
            PillTone::Primary,
            t("ui.mod_tools.title"),
            cx,
        );
        dialog.title(title).w(width).child(modal.clone())
    });
}

/// Shared 1-click post-run banner shown when a Mod Tool finishes with generated
/// files in `.written/`, letting the user promote them into `<Tool> Output`.
pub fn render_tool_output_banner(
    id_prefix: &'static str,
    game_id: GameId,
    tool_name: String,
    written_delta: usize,
    on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let primary = cx.theme().primary;
    let mod_name = format!("{} Output", tool_name.trim());
    let body = if written_delta == 1 {
        t_args("ui.mod_tools.output_banner_one", &[("tool", &tool_name)])
    } else {
        t_args(
            "ui.mod_tools.output_banner_other",
            &[("tool", &tool_name), ("count", &written_delta.to_string())],
        )
    };
    let dismiss_cb = Rc::new(on_dismiss);
    let dismiss_after_promote = Rc::clone(&dismiss_cb);
    let gid_promote = game_id.clone();
    let tool_promote = tool_name.clone();
    h_flex()
        .id(ElementId::Name(format!("{id_prefix}-banner").into()))
        .debug_selector(move || format!("{id_prefix}-banner"))
        .w_full()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_2()
        .px_3()
        .py_2p5()
        .rounded(cx.theme().radius_lg)
        .bg(primary.opacity(0.10))
        .border_1()
        .border_color(primary.opacity(0.35))
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_2()
                .child(Icon::new(IconName::Package).small().text_color(primary))
                .child(div().text_sm().child(body)),
        )
        .child(
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap_1p5()
                .child(
                    Button::new(ElementId::Name(format!("{id_prefix}-promote").into()))
                        .primary()
                        .xsmall()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::Check)
                        .label(t_args(
                            "ui.mod_tools.promote_cta",
                            &[("name", mod_name.as_str())],
                        ))
                        .on_click(move |_, w, cx| {
                            let b = backend(cx).clone();
                            let gid = gid_promote.clone();
                            let tname = tool_promote.clone();
                            let tname_toast = tool_promote.clone();
                            let on_done = Rc::clone(&dismiss_after_promote);
                            let task =
                                run(
                                    cx,
                                    async move { b.promote_written_to_mod(&gid, &tname).await },
                                );
                            w.spawn(cx, async move |cx| {
                                let res = task.await;
                                if let Err(e) = cx.update(|w, cx| match res {
                                    Ok(Some((_, count))) => {
                                        w.push_notification(
                                            Notification::success(t_args(
                                                "ui.mod_tools.promoted_toast",
                                                &[
                                                    (
                                                        "name",
                                                        &format!("{} Output", tname_toast.trim()),
                                                    ),
                                                    ("count", &count.to_string()),
                                                ],
                                            )),
                                            cx,
                                        );
                                        on_done(w, cx);
                                    }
                                    Ok(None) => {
                                        w.push_notification(
                                            Notification::info(t(
                                                "ui.mod_tools.nothing_to_promote",
                                            )),
                                            cx,
                                        );
                                        on_done(w, cx);
                                    }
                                    Err(err) => {
                                        w.push_notification(
                                            Notification::error(format!("{err:#}")),
                                            cx,
                                        );
                                    }
                                }) {
                                    tracing::debug!("tool output promote window closed: {e:#}");
                                }
                            })
                            .detach();
                        }),
                )
                .child(
                    Button::new(ElementId::Name(format!("{id_prefix}-dismiss").into()))
                        .ghost()
                        .xsmall()
                        .rounded(CAPSULE_RADIUS)
                        .icon(IconName::X)
                        .on_click(move |_, w, cx| dismiss_cb(w, cx)),
                ),
        )
        .into_any_element()
}

pub(super) struct ModToolsModal {
    pub(super) game_id: GameId,
    pub(super) game_title: String,
    pub(super) view: Option<ModsView>,
    pub(super) loading: bool,
    pub(super) checking_tool_id: Option<String>,
    pub(super) installing_tool_id: Option<String>,
    pub(super) prefix_status: HashMap<String, ModToolPrefixStatus>,
    pub(super) confirm_run: Option<ModTool>,
    pub(super) last_finished: Option<(String, usize)>,
    pub(super) adding: bool,
    pub(super) preset: ModToolPreset,
    pub(super) name_input: Entity<InputState>,
    pub(super) exe_input: Entity<InputState>,
    pub(super) args_input: Entity<InputState>,
}

impl ModToolsModal {
    fn new(
        game_id: GameId,
        game_title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("ui.mod_tools.name_placeholder"))
                .default_value(ModToolPreset::Pandora.default_name())
        });
        let exe_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("ui.mod_tools.exe_placeholder")));
        let args_input = cx
            .new(|cx| InputState::new(window, cx).placeholder(t("ui.mod_tools.args_placeholder")));

        let mut modal = Self {
            game_id: game_id.clone(),
            game_title,
            view: None,
            loading: true,
            checking_tool_id: None,
            installing_tool_id: None,
            prefix_status: HashMap::new(),
            confirm_run: None,
            last_finished: None,
            adding: false,
            preset: ModToolPreset::Pandora,
            name_input,
            exe_input,
            args_input,
        };
        modal.reload(window, cx);
        let mut rx = backend(cx).subscribe();
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(ev) = rx.recv().await {
                let alive = match ev {
                    Event::ModsChanged(id) if id == game_id => {
                        this.update_in(cx, |this, w, cx| this.reload(w, cx)).is_ok()
                    }
                    Event::ModToolFinished {
                        id,
                        tool_name,
                        written_delta,
                    } if id == game_id => this
                        .update_in(cx, |this, w, cx| {
                            if written_delta > 0 {
                                this.last_finished = Some((tool_name, written_delta));
                            }
                            this.reload(w, cx);
                        })
                        .is_ok(),
                    _ => true,
                };
                if !alive {
                    break;
                }
            }
        })
        .detach();
        modal
    }

    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = backend(cx).clone();
        let gid = self.game_id.clone();
        let task = run(cx, async move { b.mods(&gid).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(e) = this.update_in(cx, |this, _, cx| {
                this.loading = false;
                if let Ok(view) = res {
                    this.view = Some(view);
                }
                cx.notify();
            }) {
                tracing::debug!("mod tools modal closed during reload: {e:#}");
            }
        })
        .detach();
    }

    pub(super) fn select_preset(
        &mut self,
        preset: ModToolPreset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prev_default = self.preset.default_name();
        self.preset = preset;
        let current = self.name_input.read(cx).value().trim().to_string();
        if current.is_empty() || current == prev_default {
            self.name_input.update(cx, |s, cx| {
                s.set_value(preset.default_name(), window, cx);
            });
        }
        cx.notify();
    }

    pub(super) fn browse_exe(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("ui.mod_tools.pick_exe")),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(path) = paths.into_iter().next()
                && let Err(e) = this.update_in(cx, |this, w, cx| {
                    let s = path.to_string_lossy().into_owned();
                    this.exe_input.update(cx, |inp, cx| inp.set_value(s, w, cx));
                    cx.notify();
                })
            {
                tracing::debug!("mod tools modal closed during exe pick: {e:#}");
            }
        })
        .detach();
    }

    pub(super) fn save_new_tool(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name_input.read(cx).value().trim().to_string();
        let executable = self.exe_input.read(cx).value().trim().to_string();
        if executable.is_empty() {
            window.push_notification(Notification::warning(t("ui.mod_tools.exe_required")), cx);
            return;
        }
        let raw_args = self.args_input.read(cx).value().trim().to_string();
        let args = split_args(&raw_args);
        let tool = ModTool {
            id: String::new(),
            name,
            preset: self.preset,
            executable,
            args,
            working_dir: None,
            required_verbs: Vec::new(),
        };
        let b = backend(cx).clone();
        let gid = self.game_id.clone();
        let task = run(cx, async move { b.save_mod_tool(&gid, tool).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(e) = this.update_in(cx, |this, w, cx| match res {
                Ok(_) => {
                    this.adding = false;
                    this.exe_input.update(cx, |i, cx| i.set_value("", w, cx));
                    this.args_input.update(cx, |i, cx| i.set_value("", w, cx));
                    this.reload(w, cx);
                }
                Err(err) => {
                    w.push_notification(Notification::error(format!("{err:#}")), cx);
                }
            }) {
                tracing::debug!("mod tools modal closed during save: {e:#}");
            }
        })
        .detach();
    }

    pub(super) fn remove_tool(
        &mut self,
        tool_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = backend(cx).clone();
        let gid = self.game_id.clone();
        let tid = tool_id.clone();
        let task = run(cx, async move { b.remove_mod_tool(&gid, &tid).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(e) = this.update_in(cx, |this, w, cx| match res {
                Ok(()) => {
                    this.prefix_status.remove(&tool_id);
                    this.reload(w, cx);
                }
                Err(err) => w.push_notification(Notification::error(format!("{err:#}")), cx),
            }) {
                tracing::debug!("mod tools modal closed during remove: {e:#}");
            }
        })
        .detach();
    }

    pub(super) fn check_prefix(
        &mut self,
        tool_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.checking_tool_id = Some(tool_id.clone());
        cx.notify();
        let b = backend(cx).clone();
        let gid = self.game_id.clone();
        let tid = tool_id.clone();
        let task = run(cx, async move { b.check_mod_tool_prefix(&gid, &tid).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(e) = this.update_in(cx, |this, w, cx| {
                this.checking_tool_id = None;
                match res {
                    Ok(status) => {
                        this.prefix_status.insert(tool_id, status);
                    }
                    Err(err) => w.push_notification(Notification::error(format!("{err:#}")), cx),
                }
                cx.notify();
            }) {
                tracing::debug!("mod tools modal closed during prefix check: {e:#}");
            }
        })
        .detach();
    }

    pub(super) fn install_runtimes(
        &mut self,
        tool_id: String,
        verbs: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.installing_tool_id = Some(tool_id.clone());
        cx.notify();
        let b = backend(cx).clone();
        let gid = self.game_id.clone();
        let task = run(
            cx,
            async move { b.install_mod_tool_runtimes(&gid, verbs).await },
        );
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(e) = this.update_in(cx, |this, w, cx| {
                this.installing_tool_id = None;
                match res {
                    Ok(()) => {
                        w.push_notification(
                            Notification::success(t("ui.mod_tools.runtimes_installed")),
                            cx,
                        );
                        this.check_prefix(tool_id, w, cx);
                    }
                    Err(err) => w.push_notification(Notification::error(format!("{err:#}")), cx),
                }
                cx.notify();
            }) {
                tracing::debug!("mod tools modal closed during runtime install: {e:#}");
            }
        })
        .detach();
    }

    pub(super) fn launch_confirmed(
        &mut self,
        tool: ModTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.confirm_run = None;
        cx.notify();
        let b = backend(cx).clone();
        let gid = self.game_id.clone();
        let tid = tool.id.clone();
        let name = tool.name.clone();
        let task = run(cx, async move { b.run_mod_tool(&gid, &tid).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            if let Err(e) = this.update_in(cx, |_, w, cx| match res {
                Ok(()) => {
                    w.push_notification(
                        Notification::info(t_args(
                            "ui.mod_tools.launched_toast",
                            &[("tool", name.as_str())],
                        )),
                        cx,
                    );
                }
                Err(err) => w.push_notification(Notification::error(format!("{err:#}")), cx),
            }) {
                tracing::debug!("mod tools modal closed during launch: {e:#}");
            }
        })
        .detach();
    }
}

fn split_args(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    for ch in raw.chars() {
        match ch {
            '"' => in_quotes = !in_quotes,
            c if c.is_whitespace() && !in_quotes => {
                if !current.is_empty() {
                    out.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

/// Short human-readable label for a [`irori_services_mods::ModDeployMethod`].
pub fn deploy_method_label(method: irori_services_mods::ModDeployMethod) -> SharedString {
    match method {
        irori_services_mods::ModDeployMethod::Auto => t("ui.mod_deploy.auto"),
        irori_services_mods::ModDeployMethod::Vfs => t("ui.mod_deploy.vfs"),
        irori_services_mods::ModDeployMethod::Hardlinks => t("ui.mod_deploy.hardlinks"),
        irori_services_mods::ModDeployMethod::Symlinks => t("ui.mod_deploy.symlinks"),
    }
}

#[cfg(test)]
mod tests {
    use super::split_args;

    #[test]
    fn split_args_handles_quoted_paths() {
        assert_eq!(
            split_args(r#"-o:"C:\Output Folder" --sse"#),
            vec![r"-o:C:\Output Folder", "--sse"]
        );
        assert!(split_args("   ").is_empty());
    }
}
