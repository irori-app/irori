//! What the graphics mod panels of the Tools section share: the channel an
//! install reports its steps and download progress through, the texts of
//! steps and errors, the notice after a removal that names the files Irori
//! kept because they changed, and the event a panel sends when it changed
//! what another panel shows.

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, ElementId, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_core::install::ProgressSink;
use irori_reshade::shader_packs::{SHADER_PACKS, ShaderPackId};
use irori_reshade::{GraphicsMod, RemoveReport, ReshadeError, Step};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::{hairline_color, hover_wash};
use tokio::sync::mpsc::UnboundedReceiver;

use crate::widgets::{CAPSULE_RADIUS, info_tip_icon, semantic_pill_tag};

/// A panel changed a graphics mod in a way the other panel shows: RenoDX
/// installed ReShade's build with add-on support, or removing ReShade took
/// RenoDX with it.
pub(crate) struct GraphicsModsChanged;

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
        Some(ReshadeError::UnsupportedArch) => t(match kind {
            GraphicsMod::Reshade | GraphicsMod::Renodx => "settings.reshade.error.arch",
            GraphicsMod::Optiscaler => "settings.optiscaler.error.arch",
        }),
        Some(ReshadeError::DllTaken { name }) => t_args(
            match kind {
                GraphicsMod::Reshade => "settings.reshade.error.dll_taken",
                GraphicsMod::Renodx => "settings.renodx.error.file_taken",
                GraphicsMod::Optiscaler => "settings.optiscaler.error.dll_taken",
            },
            &[("file", name)],
        ),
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
        None => format!("{e:#}").into(),
    }
}

/// What an install is doing, in the interface language.
pub(crate) fn step_text(step: Step) -> SharedString {
    t(match step {
        Step::Checking => "settings.reshade.step.checking",
        Step::DownloadingReshade => "settings.reshade.step.reshade",
        Step::DownloadingShaders => "settings.reshade.step.shaders",
        Step::DownloadingCompiler => "settings.reshade.step.compiler",
        Step::DownloadingAddon => "settings.renodx.step.mod",
        Step::DownloadingOptiscaler => "settings.optiscaler.step.downloading",
        Step::DownloadingFakenvapi => "settings.optiscaler.step.fakenvapi",
        Step::DownloadingOptipatcher => "settings.optiscaler.step.optipatcher",
        Step::Writing => "settings.reshade.step.writing",
    })
}

/// What a running install reports.
pub(crate) enum Report {
    Step(Step),
    Percent(Option<f32>),
}

/// How an install reports its steps.
pub(crate) type StepSink = Arc<dyn Fn(Step) + Send + Sync>;

/// The step reporter and progress sink of an install, and the receiving end
/// the panel reads them from.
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

/// The success notice after removing a mod: `removed` as its text, or as
/// its title above the files that were kept.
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
    let key = if report.kept.len() == 1 {
        "settings.reshade.kept_one"
    } else {
        "settings.reshade.kept_other"
    };
    Notification::success(t_args(key, &[("count", &count), ("files", &files)])).title(removed)
}

/// Circular tinted icon halo used in Shaders & HDR tool headers (`ReShade`,
/// `RenoDX HDR`, `vkBasalt`).
pub(crate) fn mod_icon_halo(icon: IconName, accented: bool, cx: &App) -> Div {
    let (primary, muted_fg, secondary) = {
        let th = cx.theme();
        (th.primary, th.muted_foreground, th.secondary)
    };
    let border = hairline_color(cx);
    let mut halo = div()
        .size(rems(2.25))
        .flex_shrink_0()
        .rounded_full()
        .border_1()
        .flex()
        .items_center()
        .justify_center();
    if accented {
        halo = halo
            .bg(primary.opacity(0.14))
            .border_color(primary.opacity(0.45))
            .child(Icon::new(icon).small().text_color(primary));
    } else {
        halo = halo
            .bg(secondary.opacity(0.45))
            .border_color(border)
            .child(Icon::new(icon).small().text_color(muted_fg));
    }
    halo
}

/// Shared collapsible 1-click shader packs section rendered inline at the
/// bottom of `ReshadePanel` or `VkBasaltPanel` (no nested card-in-card boxes).
#[allow(clippy::too_many_arguments)]
pub(crate) fn shader_packs_disclosure(
    id_prefix: &'static str,
    title: SharedString,
    tip_key: &'static str,
    tip_text: SharedString,
    installed_packs: &[ShaderPackId],
    busy_pack: Option<ShaderPackId>,
    disabled: bool,
    open: bool,
    open_shaders_dir: Option<PathBuf>,
    on_toggle: impl Fn(&mut Window, &mut App) + Clone + 'static,
    on_install: impl Fn(ShaderPackId, &mut Window, &mut App) + Clone + 'static,
    on_uninstall: impl Fn(ShaderPackId, &mut Window, &mut App) + Clone + 'static,
    cx: &App,
) -> AnyElement {
    let (muted_fg, primary, secondary) = {
        let th = cx.theme();
        (th.muted_foreground, th.primary, th.secondary)
    };
    let border = hairline_color(cx);
    let hover = hover_wash(cx);
    let installed_count = installed_packs.len();
    let count_pill = (installed_count > 0).then(|| {
        let count_label: SharedString = format!("{installed_count}/{}", SHADER_PACKS.len()).into();
        semantic_pill_tag(count_label, primary, cx)
    });

    let on_toggle_chevron = on_toggle.clone();
    let header = h_flex()
        .w_full()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_2()
        .px_4()
        .py_2p5()
        .child(
            h_flex()
                .id(ElementId::Name(format!("{id_prefix}-packs-toggle").into()))
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_2()
                .cursor_pointer()
                .rounded_md()
                .hover(move |s| s.bg(hover))
                .on_click(move |_, window, cx| on_toggle(window, cx))
                .child(div().text_xs().font_semibold().child(title))
                .children(count_pill)
                .child(info_tip_icon(tip_key, tip_text, cx)),
        )
        .child(
            h_flex()
                .items_center()
                .gap_1p5()
                .flex_shrink_0()
                .when(open, |row| {
                    row.when_some(open_shaders_dir, |row, dir| {
                        row.child(
                            Button::new(ElementId::Name(
                                format!("{id_prefix}-open-shaders-dir").into(),
                            ))
                            .outline()
                            .xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::FolderOpen)
                            .label(t("settings.postfx.open_shaders"))
                            .on_click(move |_, _, cx| cx.open_with_system(&dir)),
                        )
                    })
                })
                .child(
                    Button::new(ElementId::Name(format!("{id_prefix}-packs-chevron").into()))
                        .ghost()
                        .xsmall()
                        .rounded(CAPSULE_RADIUS)
                        .icon(if open {
                            IconName::ChevronUp
                        } else {
                            IconName::ChevronDown
                        })
                        .on_click(move |_, window, cx| on_toggle_chevron(window, cx)),
                ),
        );

    let body = open.then(|| {
        v_flex()
            .w_full()
            .bg(secondary.opacity(0.22))
            .children(SHADER_PACKS.iter().map(|spec| {
                let installed = installed_packs.contains(&spec.id);
                let pack_id = spec.id;
                let on_install = on_install.clone();
                let on_uninstall = on_uninstall.clone();
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_4()
                    .py_2p5()
                    .border_t_1()
                    .border_color(border)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(rems(12.))
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_1p5()
                                    .child(div().text_xs().font_semibold().child(spec.name))
                                    .when(installed, |r| {
                                        r.child(semantic_pill_tag(
                                            t("settings.postfx.pack.installed"),
                                            primary,
                                            cx,
                                        ))
                                    }),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted_fg)
                                    .child(t(spec.description_key)),
                            ),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .flex_shrink_0()
                            .when(installed, |row| {
                                row.child(
                                    Button::new(ElementId::Name(
                                        format!("{id_prefix}-pack-remove-{}", spec.slug).into(),
                                    ))
                                    .ghost()
                                    .danger()
                                    .xsmall()
                                    .rounded(CAPSULE_RADIUS)
                                    .icon(IconName::Trash)
                                    .tooltip(t("settings.postfx.pack.uninstall"))
                                    .disabled(disabled || busy_pack.is_some())
                                    .on_click(
                                        move |_, window, cx| on_uninstall(pack_id, window, cx),
                                    ),
                                )
                            })
                            .child(
                                Button::new(ElementId::Name(
                                    format!("{id_prefix}-pack-{}", spec.slug).into(),
                                ))
                                .outline()
                                .xsmall()
                                .rounded(CAPSULE_RADIUS)
                                .label(if installed {
                                    t("settings.postfx.pack.reinstall")
                                } else {
                                    t("settings.postfx.pack.install")
                                })
                                .loading(busy_pack == Some(pack_id))
                                .disabled(disabled || busy_pack.is_some())
                                .on_click(move |_, window, cx| on_install(pack_id, window, cx)),
                            ),
                    )
            }))
    });

    v_flex()
        .w_full()
        .border_t_1()
        .border_color(border)
        .child(header)
        .children(body)
        .into_any_element()
}
