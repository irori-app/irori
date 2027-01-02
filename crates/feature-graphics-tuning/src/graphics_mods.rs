//! Shared state, async helpers, i18n text, and UI chrome for the graphics mod
//! panels (`ReShade`, `RenoDX`, `OptiScaler`, `vkBasalt`).

use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable as _, StyledExt as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, InteractiveElement as _, IntoElement as _,
    ParentElement as _, PathPromptOptions, SharedString, Styled as _, Window, div,
};
use irori_core::{GameId, cmd_spec::CancellationToken, install::ProgressSink};
use irori_reshade::shader_packs::{SHADER_PACKS, ShaderPackId};
use irori_reshade::{GraphicsMod, RemoveReport, ReshadeError, Step};
use irori_services_media_tuning::supports_reshade;
use irori_ui::components::{
    CapsuleBtn, CapsuleBtnVariant, DisclosureRow, Pill, PillTone, RowClickFn, SettingRow, ToggleFn,
    divided_stack,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::{UiColors, backend};
use tokio::sync::mpsc::UnboundedReceiver;

use irori_ui::settings_widgets::{ConfirmDialogSpec, group_panel, muted};

/// Emitted when one graphics-mod panel changes state visible to sibling panels.
pub(crate) struct GraphicsModsChanged;

#[derive(Default)]
pub(crate) enum ModLoad<T> {
    #[default]
    Idle,
    Loading,
    Ready(Box<T>),
    Failed(SharedString),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ModBusy {
    Installing,
    Toggling,
    Removing,
}

/// Shared load + install-progress state embedded by `ReshadePanel` and `RenodxPanel`.
pub(crate) struct ModState<T> {
    pub load: ModLoad<T>,
    pub busy: Option<ModBusy>,
    pub step: Option<Step>,
    pub percent: Option<f32>,
    pub cancel: Option<CancellationToken>,
}

impl<T> Default for ModState<T> {
    fn default() -> Self {
        Self {
            load: ModLoad::Idle,
            busy: None,
            step: None,
            percent: None,
            cancel: None,
        }
    }
}

impl<T> ModState<T> {
    pub(crate) fn status(&self) -> Option<&T> {
        match &self.load {
            ModLoad::Ready(s) => Some(s),
            _ => None,
        }
    }

    pub(crate) fn begin_install(
        &mut self,
    ) -> (
        StepSink,
        ProgressSink,
        UnboundedReceiver<Report>,
        CancellationToken,
    ) {
        self.busy = Some(ModBusy::Installing);
        self.step = None;
        self.percent = None;
        let cancel = CancellationToken::new();
        self.cancel = Some(cancel.clone());
        let (step, progress, rx) = progress_channel();
        (step, progress, rx, cancel)
    }

    pub(crate) fn apply_report(&mut self, report: Report) {
        match report {
            Report::Step(s) => {
                self.step = Some(s);
                self.percent = None;
            }
            Report::Percent(p) => self.percent = p,
        }
    }

    pub(crate) fn finish(&mut self) {
        self.busy = None;
        self.cancel = None;
        self.step = None;
        self.percent = None;
    }

    pub(crate) fn cancel(&self) {
        if let Some(c) = &self.cancel {
            c.cancel();
        }
    }
}

pub(crate) use irori_ui::components::CapsuleBtnExt;

pub(crate) fn reset_feedback(
    changed: bool,
    label: SharedString,
    window: &mut Window,
    cx: &mut App,
) {
    let status = t(if changed {
        "settings.graphics.restored"
    } else {
        "settings.graphics.unchanged"
    });
    window.push_notification(Notification::info(format!("{label} · {status}")), cx);
}

pub(crate) fn dyn_id(id: impl Into<SharedString>) -> ElementId {
    ElementId::Name(id.into())
}

pub(crate) fn dyn_btn(
    id: impl Into<SharedString>,
    variant: CapsuleBtnVariant,
    label: impl Into<SharedString>,
) -> CapsuleBtn {
    let mut b = CapsuleBtn::new(dyn_id(id), variant);
    b.label = Some(label.into());
    b
}

pub(crate) fn game_title(id: &GameId, cx: &App) -> String {
    backend(cx)
        .game(id)
        .map(|g| g.title.clone())
        .unwrap_or_else(|| id.app_name.to_string())
}

pub(crate) fn game_supports_reshade(id: &GameId, cx: &App) -> bool {
    backend(cx).game(id).is_some_and(|g| supports_reshade(&g))
}

pub(crate) fn spawn_task<V, T, Fut>(
    window: &mut Window,
    cx: &mut Context<V>,
    fut: Fut,
    on_done: impl FnOnce(&mut V, anyhow::Result<T>, &mut Window, &mut Context<V>) + 'static,
) where
    V: 'static,
    T: Send + 'static,
    Fut: Future<Output = anyhow::Result<T>> + Send + 'static,
{
    let task = irori_ui::run(cx, fut);
    cx.spawn_in(window, async move |this, cx| {
        let res = task.await;
        this.update_in(cx, |this, w, cx| on_done(this, res, w, cx))
            .ok();
    })
    .detach();
}

pub(crate) fn pick_single_file<V: 'static>(
    prompt: SharedString,
    window: &mut Window,
    cx: &mut Context<V>,
    on_pick: impl FnOnce(&mut V, PathBuf, &mut Window, &mut Context<V>) + 'static,
) {
    let rx = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(prompt),
    });
    cx.spawn_in(window, async move |this, cx| {
        if let Ok(Ok(Some(paths))) = rx.await
            && let Some(path) = paths.into_iter().next()
        {
            this.update_in(cx, |this, w, cx| on_pick(this, path, w, cx))
                .ok();
        }
    })
    .detach();
}

pub(crate) fn spawn_progress_drain<V: 'static>(
    mut rx: UnboundedReceiver<Report>,
    window: &mut Window,
    cx: &mut Context<V>,
    on_report: impl Fn(&mut V, Report) + 'static,
) {
    cx.spawn_in(window, async move |this, cx| {
        while let Some(report) = rx.recv().await {
            if this
                .update(cx, |this, cx| {
                    on_report(this, report);
                    cx.notify();
                })
                .is_err()
            {
                break;
            }
        }
    })
    .detach();
}

pub(crate) fn confirm_spec(
    id_prefix: &'static str,
    icon: IconName,
    title: SharedString,
    description: SharedString,
    confirm_label: SharedString,
    danger: bool,
) -> ConfirmDialogSpec {
    ConfirmDialogSpec {
        id_prefix,
        icon,
        title,
        description,
        confirm_label,
        danger,
    }
}

pub(crate) fn confirm_panel_action<V: 'static>(
    spec: ConfirmDialogSpec,
    window: &mut Window,
    cx: &mut Context<V>,
    on_ok: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
) {
    let modal = irori_ui::components::ConfirmModalSpec::new(
        spec.id_prefix,
        spec.icon,
        spec.title,
        spec.description,
        t("settings.common.cancel"),
        spec.confirm_label,
    )
    .danger(spec.danger);
    irori_ui::components::open_confirm_for_entity(modal, window, cx, on_ok);
}

pub(crate) fn notify_install_result<T>(
    res: anyhow::Result<T>,
    installed_msg: SharedString,
    cancelled_msg: SharedString,
    err_title: SharedString,
    kind: GraphicsMod,
    window: &mut Window,
    cx: &mut App,
) {
    let notice = match res {
        Ok(_) => Notification::success(installed_msg),
        Err(e) if irori_runtime::is_cancelled(&e) => Notification::info(cancelled_msg),
        Err(e) => Notification::error(error_text(&e, kind)).title(err_title),
    };
    window.push_notification(notice, cx);
}

pub(crate) fn notify_remove_result(
    res: anyhow::Result<RemoveReport>,
    removed_msg: SharedString,
    err_title: SharedString,
    kind: GraphicsMod,
    window: &mut Window,
    cx: &mut App,
) {
    let notice = match res {
        Ok(report) => removed_notification(removed_msg, &report),
        Err(e) => Notification::error(error_text(&e, kind)).title(err_title),
    };
    window.push_notification(notice, cx);
}

pub(crate) fn notify_pack_op(
    install: bool,
    pack_name: &str,
    res: anyhow::Result<usize>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    match res {
        Ok(files) => {
            let count = files.to_string();
            let args = [("name", pack_name), ("count", count.as_str())];
            let msg = if install {
                t_args("settings.postfx.pack.installed_notice", &args)
            } else {
                t_args("settings.postfx.pack.uninstalled_notice", &args)
            };
            window.push_notification(Notification::success(msg), cx);
            true
        }
        Err(e) => {
            let title = if install {
                t("settings.postfx.pack.install_failed")
            } else {
                t("settings.postfx.pack.uninstall_failed")
            };
            window.push_notification(Notification::error(format!("{e:#}")).title(title), cx);
            false
        }
    }
}

/// The message for a failed operation on `kind`, in the interface language.
pub(crate) fn error_text(e: &anyhow::Error, kind: GraphicsMod) -> SharedString {
    match ReshadeError::of(e) {
        Some(ReshadeError::Banned { exe }) => {
            t_args("settings.reshade.error.banned", &[("program", exe)])
        }
        Some(ReshadeError::NoApi) => t("settings.reshade.error.no_api"),
        Some(ReshadeError::Unsupported(api)) => t_args(
            "settings.reshade.error.unsupported",
            &[("api", api.label())],
        ),
        Some(ReshadeError::UnsupportedArch) => match kind {
            GraphicsMod::Reshade | GraphicsMod::Renodx => t("settings.reshade.error.arch"),
            GraphicsMod::Optiscaler => t("settings.optiscaler.error.arch"),
            GraphicsMod::Dlss => t("settings.dlss.error.arch"),
        },
        Some(ReshadeError::DllTaken { name }) => match kind {
            GraphicsMod::Reshade => t_args("settings.reshade.error.dll_taken", &[("file", name)]),
            GraphicsMod::Renodx => t_args("settings.renodx.error.file_taken", &[("file", name)]),
            GraphicsMod::Optiscaler => {
                t_args("settings.optiscaler.error.dll_taken", &[("file", name)])
            }
            GraphicsMod::Dlss => t_args("settings.dlss.error.file_taken", &[("file", name)]),
        },
        Some(ReshadeError::ManualInstall { name }) => {
            t_args("settings.reshade.error.manual", &[("file", name)])
        }
        Some(ReshadeError::OutsideGame) => t("settings.reshade.error.outside"),
        Some(ReshadeError::NotAddon) => t("settings.renodx.error.not_addon"),
        Some(ReshadeError::AddonArch) => t("settings.renodx.error.arch"),
        Some(ReshadeError::NoAddonBuild) => t("settings.renodx.error.no_build"),
        Some(ReshadeError::AddonTaken { name }) => {
            t_args("settings.renodx.error.addon_taken", &[("file", name)])
        }
        Some(ReshadeError::NotNgxDll) => t("settings.dlss.error.not_ngx"),
        Some(ReshadeError::NgxArch) => t("settings.dlss.error.arch"),
        Some(ReshadeError::InvalidOptiscalerArchive { reason }) => t_args(
            "settings.optiscaler.error.invalid_archive",
            &[("reason", reason)],
        ),
        Some(ReshadeError::DlssInUse { games }) => {
            let count = games.to_string();
            if *games == 1 {
                t("settings.dlss.error.in_use_one")
            } else {
                t_args(
                    "settings.dlss.error.in_use_other",
                    &[("count", count.as_str())],
                )
            }
        }
        None => format!("{e:#}").into(),
    }
}

/// What an install is doing, in the interface language.
pub(crate) fn step_text(step: Step) -> SharedString {
    match step {
        Step::Checking => t("settings.reshade.step.checking"),
        Step::DownloadingReshade => t("settings.reshade.step.reshade"),
        Step::DownloadingShaders => t("settings.reshade.step.shaders"),
        Step::DownloadingCompiler => t("settings.reshade.step.compiler"),
        Step::DownloadingAddon => t("settings.renodx.step.mod"),
        Step::DownloadingOptiscaler => t("settings.optiscaler.step.downloading"),
        Step::DownloadingFakenvapi => t("settings.optiscaler.step.fakenvapi"),
        Step::DownloadingOptipatcher => t("settings.optiscaler.step.optipatcher"),
        Step::DownloadingAnrFg => t("settings.optiscaler.step.anr_fg"),
        Step::Writing => t("settings.reshade.step.writing"),
    }
}

pub(crate) enum Report {
    Step(Step),
    Percent(Option<f32>),
}

pub(crate) type StepSink = Arc<dyn Fn(Step) + Send + Sync>;

pub(crate) fn progress_channel() -> (StepSink, ProgressSink, UnboundedReceiver<Report>) {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Report>();
    let step_tx = tx.clone();
    let step: StepSink = Arc::new(move |s| {
        let _ = step_tx.send(Report::Step(s));
    });
    let progress: ProgressSink = Arc::new(move |p| {
        let _ = tx.send(Report::Percent(p.percent));
    });
    (step, progress, rx)
}

pub(crate) fn removed_notification(removed: SharedString, report: &RemoveReport) -> Notification {
    if report.kept.is_empty() {
        return Notification::success(removed);
    }
    let files = report
        .kept
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(", ");
    let count = report.kept.len().to_string();
    let args = [("count", count.as_str()), ("files", files.as_str())];
    let body = if report.kept.len() == 1 {
        t_args("settings.reshade.kept_one", &args)
    } else {
        t_args("settings.reshade.kept_other", &args)
    };
    Notification::success(body).title(removed)
}

pub(crate) fn anticheat_pill(anticheat: &[String]) -> Option<AnyElement> {
    (!anticheat.is_empty())
        .then(|| Pill::tonal(anticheat.join(", ").into(), PillTone::Warning).into_any_element())
}

pub(crate) fn label_with_tip(
    label: SharedString,
    tip_key: &'static str,
    tip_text: SharedString,
    medium: bool,
    cx: &App,
) -> Div {
    h_flex()
        .items_center()
        .gap_1p5()
        .min_w_0()
        .child(
            div()
                .text_xs()
                .when(medium, |d| d.font_medium())
                .child(label),
        )
        .child(irori_ui::tooltip::info_tip(tip_key, tip_text, cx))
}

pub(crate) fn hero_badges(
    tip_key: &'static str,
    tip_text: SharedString,
    badges: Vec<AnyElement>,
    cx: &App,
) -> AnyElement {
    h_flex()
        .flex_wrap()
        .items_center()
        .gap_1p5()
        .child(irori_ui::tooltip::info_tip(tip_key, tip_text, cx))
        .children(badges)
        .into_any_element()
}

pub(crate) fn tonal_strip(cx: &App) -> Div {
    h_flex()
        .w_full()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_2()
        .px_4()
        .py_2p5()
        .bg(UiColors::of(cx).secondary.opacity(0.35))
}

pub(crate) struct InstalledActionsSpec {
    pub id_prefix: &'static str,
    pub enabled: bool,
    pub incomplete: bool,
    pub busy: bool,
    pub removing: bool,
    pub update: Option<(SharedString, RowClickFn)>,
    pub on_remove: RowClickFn,
    pub enabled_a11y: SharedString,
    pub on_toggle: ToggleFn,
}

pub(crate) fn installed_mod_actions(spec: InstalledActionsSpec) -> Vec<AnyElement> {
    let pfx = spec.id_prefix;
    let mut actions = Vec::with_capacity(3);
    if let Some((label, on_update)) = spec.update {
        actions.push(
            dyn_btn(format!("{pfx}-update"), CapsuleBtnVariant::Outline, label)
                .xs()
                .with_disabled(spec.busy)
                .on_click_fn(move |ev, w, cx| on_update(ev, w, cx))
                .into_any_element(),
        );
    }
    let on_remove = spec.on_remove;
    actions.push(
        dyn_btn(
            format!("{pfx}-remove"),
            CapsuleBtnVariant::Ghost,
            t("settings.common.remove"),
        )
        .xs()
        .with_loading(spec.removing)
        .with_disabled(spec.busy)
        .on_click_fn(move |ev, w, cx| on_remove(ev, w, cx))
        .into_any_element(),
    );
    if !spec.incomplete {
        let on_toggle = spec.on_toggle;
        actions.push(
            Switch::new(dyn_id(format!("{pfx}-enabled")))
                .checked(spec.enabled)
                .disabled(spec.busy)
                .accessibility_label(spec.enabled_a11y)
                .on_change(move |on, w, cx| on_toggle(on, w, cx))
                .into_any_element(),
        );
    }
    actions
}

pub(crate) struct ModStateLabels {
    pub id_prefix: &'static str,
    pub debug_id: Option<&'static str>,
    pub title: SharedString,
    pub checking: SharedString,
}

pub(crate) fn render_mod_state<V, T>(
    labels: ModStateLabels,
    state: &ModState<T>,
    on_cancel: RowClickFn,
    on_retry: RowClickFn,
    render_ready: impl FnOnce(&T, &mut Context<V>) -> AnyElement,
    cx: &mut Context<V>,
) -> AnyElement {
    let wrap = |child: AnyElement, cx: &App| {
        group_panel(cx)
            .when_some(labels.debug_id, |d, sel| {
                d.debug_selector(move || sel.to_string())
            })
            .child(child)
            .into_any_element()
    };
    let pfx = labels.id_prefix;
    if state.busy == Some(ModBusy::Installing) {
        let mut text = state
            .step
            .map(step_text)
            .unwrap_or_else(|| t("settings.reshade.step.checking"))
            .to_string();
        if let Some(p) = state.percent {
            text = format!("{text} {}%", p.round() as u32);
        }
        let ctrl = h_flex()
            .gap_2()
            .child(
                CapsuleBtn::new(
                    dyn_id(format!("{pfx}-installing")),
                    CapsuleBtnVariant::Ghost,
                )
                .with_loading(true),
            )
            .child(
                dyn_btn(
                    format!("{pfx}-cancel"),
                    CapsuleBtnVariant::Outline,
                    t("settings.common.cancel"),
                )
                .with_disabled(state.cancel.as_ref().is_none_or(|c| c.is_cancelled()))
                .on_click_fn(move |ev, w, cx| on_cancel(ev, w, cx)),
            )
            .into_any_element();
        return wrap(
            SettingRow::new(labels.title, ctrl)
                .help(text.into())
                .into_any_element(),
            cx,
        );
    }
    match &state.load {
        ModLoad::Idle | ModLoad::Loading => wrap(
            div()
                .px_4()
                .py_3()
                .child(muted(labels.checking, cx))
                .into_any_element(),
            cx,
        ),
        ModLoad::Failed(e) => {
            let retry = dyn_btn(
                format!("{pfx}-retry"),
                CapsuleBtnVariant::Outline,
                t("settings.common.try_again"),
            )
            .on_click_fn(move |ev, w, cx| on_retry(ev, w, cx))
            .into_any_element();
            let mut row = SettingRow::new(labels.title, retry);
            row.error = Some(e.clone());
            wrap(row.into_any_element(), cx)
        }
        ModLoad::Ready(status) => render_ready(status, cx),
    }
}

pub(crate) struct ShaderPacksSpec<'a> {
    pub id_prefix: &'static str,
    pub title: SharedString,
    pub tip_key: &'static str,
    pub tip_text: SharedString,
    pub installed_packs: &'a [ShaderPackId],
    pub busy_pack: Option<ShaderPackId>,
    pub disabled: bool,
    pub open: bool,
    pub open_shaders_dir: Option<PathBuf>,
}

/// Collapsible 1-click shader packs section rendered inline inside `ReshadePanel` / `VkBasaltPanel`.
pub(crate) fn shader_packs_disclosure<V: 'static>(
    spec: ShaderPacksSpec<'_>,
    on_toggle: fn(&mut V, &mut Context<V>),
    on_pack: fn(&mut V, ShaderPackId, bool, &mut Window, &mut Context<V>),
    cx: &mut Context<V>,
) -> AnyElement {
    let c = UiColors::of(cx);
    let pfx = spec.id_prefix;
    let summary = (!spec.installed_packs.is_empty()).then(|| {
        SharedString::from(format!(
            "{}/{}",
            spec.installed_packs.len(),
            SHADER_PACKS.len()
        ))
    });
    let header = DisclosureRow::new(
        dyn_id(format!("{pfx}-packs-toggle")),
        spec.title,
        spec.open,
        Box::new(cx.listener(move |this, _, _, cx| on_toggle(this, cx))),
    )
    .opt_summary(summary);

    let body = spec.open.then(|| {
        let mut rows: Vec<AnyElement> = Vec::with_capacity(SHADER_PACKS.len() + 1);
        if let Some(dir) = spec.open_shaders_dir {
            rows.push(
                tonal_strip(cx)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(c.muted)
                            .child(spec.tip_text),
                    )
                    .child(
                        dyn_btn(
                            format!("{pfx}-open-shaders-dir"),
                            CapsuleBtnVariant::Outline,
                            t("settings.postfx.open_shaders"),
                        )
                        .xs()
                        .with_icon(IconName::FolderOpen)
                        .on_click_fn(move |_, _, cx| cx.open_with_system(&dir)),
                    )
                    .into_any_element(),
            );
        } else {
            rows.push(
                h_flex()
                    .w_full()
                    .px_4()
                    .py_2()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(c.muted)
                            .child(spec.tip_text.clone()),
                    )
                    .child(irori_ui::tooltip::info_tip(spec.tip_key, spec.tip_text, cx))
                    .into_any_element(),
            );
        }
        for pack in SHADER_PACKS {
            let installed = spec.installed_packs.contains(&pack.id);
            let pid = pack.id;
            let btn_disabled = spec.disabled || spec.busy_pack.is_some();
            let actions = h_flex()
                .items_center()
                .gap_1p5()
                .when(installed, |row| {
                    row.child(
                        CapsuleBtn::new(
                            dyn_id(format!("{pfx}-pack-remove-{}", pack.slug)),
                            CapsuleBtnVariant::Danger,
                        )
                        .xs()
                        .with_icon(IconName::Trash)
                        .with_tip(t("settings.postfx.pack.uninstall"))
                        .with_disabled(btn_disabled)
                        .on_click_fn(
                            cx.listener(move |this, _, w, cx| on_pack(this, pid, false, w, cx)),
                        ),
                    )
                })
                .child(
                    dyn_btn(
                        format!("{pfx}-pack-{}", pack.slug),
                        CapsuleBtnVariant::Outline,
                        if installed {
                            t("settings.postfx.pack.reinstall")
                        } else {
                            t("settings.postfx.pack.install")
                        },
                    )
                    .xs()
                    .with_loading(spec.busy_pack == Some(pid))
                    .with_disabled(btn_disabled)
                    .on_click_fn(
                        cx.listener(move |this, _, w, cx| on_pack(this, pid, true, w, cx)),
                    ),
                );
            let mut row = SettingRow::new(pack.name.into(), actions.into_any_element())
                .help(t(pack.description_key));
            if installed {
                row.status = Some(
                    Pill::tonal(t("settings.postfx.pack.installed"), PillTone::Primary)
                        .into_any_element(),
                );
            }
            rows.push(row.into_any_element());
        }
        div()
            .w_full()
            .bg(c.secondary.opacity(0.22))
            .border_t_1()
            .border_color(c.hairline)
            .child(divided_stack(rows, cx))
    });

    v_flex()
        .w_full()
        .border_t_1()
        .border_color(c.hairline)
        .child(header)
        .children(body)
        .into_any_element()
}
