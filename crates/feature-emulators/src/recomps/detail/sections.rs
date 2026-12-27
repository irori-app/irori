//! Source selector, features list, and requirement strip sections for
//! [`RecompDetailDialog`].

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_core::{HostPlatform, InstallPlatform};
use irori_ui::components::CapsuleBtnVariant;
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::recomp::{CatalogEntry, CatalogSource};
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::surface::{icon_halo, surface_inset};
use irori_ui::theme::UiColors;

use crate::common::{cap_btn_xs, heading_xs, info_tip, muted_xs, segmented_pill, segmented_track};

use super::super::actions::neutral_pill;
use super::super::folders::open_recomp_folders_dialog;
use super::super::query::collect_feature_chips;
use super::super::recomp_store;
use super::{MAX_FEATURE_CHIPS, RecompDetailDialog, close_and_defer};

impl RecompDetailDialog {
    /// Host-playable distinct catalog sources for `entry` (`RecompLauncher`, `Quiver`),
    /// each paired with its best version string and verified flag.
    pub(super) fn host_source_options(
        &self,
        entry: &CatalogEntry,
    ) -> Vec<(CatalogSource, String, bool)> {
        let host_ok = |p: InstallPlatform| match HostPlatform::current() {
            HostPlatform::Windows => p == InstallPlatform::Windows,
            HostPlatform::Linux => matches!(p, InstallPlatform::Linux | InstallPlatform::Windows),
            HostPlatform::Mac => matches!(p, InstallPlatform::Mac | InstallPlatform::Windows),
        };
        let mut by_source: Vec<(CatalogSource, String, bool)> = Vec::new();
        for src in [CatalogSource::RecompLauncher, CatalogSource::Quiver] {
            let preferred = entry
                .builds
                .iter()
                .filter(|b| b.source == src && host_ok(b.platform))
                .max_by_key(|b| (!b.platform.needs_wine(), b.verified));
            if let Some(b) = preferred {
                by_source.push((src, b.version.clone(), b.verified));
            }
        }
        by_source
    }

    pub(super) fn effective_source(&self, entry: &CatalogEntry) -> Option<CatalogSource> {
        let opts = self.host_source_options(entry);
        if let Some(sel) = self.selected_source
            && opts.iter().any(|(s, _, _)| *s == sel)
        {
            return Some(sel);
        }
        opts.first().map(|(s, _, _)| *s)
    }

    pub(super) fn render_sources_section(
        &self,
        entry: &CatalogEntry,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let opts = self.host_source_options(entry);
        if opts.len() < 2 {
            return None;
        }
        let c = UiColors::of(cx);
        let active = self.effective_source(entry);
        Some(
            v_flex()
                .gap_1p5()
                .child(heading_xs(t("manage.recomps.detail.sources_heading"), cx))
                .child(
                    segmented_track(cx)
                        .flex_wrap()
                        .children(opts.into_iter().enumerate().map(
                            |(ix, (src, ver, verified))| {
                                let label: SharedString = if ver.is_empty() {
                                    SharedString::new_static(src.label())
                                } else {
                                    format!("{} · {ver}", src.label()).into()
                                };
                                segmented_pill(
                                    ElementId::Name(format!("recomp-src-{ix}").into()),
                                    active == Some(src),
                                    c.primary,
                                    cx,
                                )
                                .when(verified, |pill| {
                                    pill.child(
                                        Icon::new(IconName::Check).xsmall().text_color(c.success),
                                    )
                                })
                                .child(label)
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.selected_source = Some(src);
                                        cx.notify();
                                    },
                                ))
                            },
                        )),
                )
                .into_any_element(),
        )
    }

    pub(super) fn render_features_section(
        &self,
        entry: &CatalogEntry,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let all_features = collect_feature_chips(entry);
        if all_features.is_empty() {
            return None;
        }
        let hidden = all_features.len().saturating_sub(MAX_FEATURE_CHIPS);
        let visible = if self.expanded_features {
            all_features
        } else {
            all_features.into_iter().take(MAX_FEATURE_CHIPS).collect()
        };

        Some(
            v_flex()
                .gap_1p5()
                .child(heading_xs(t("manage.recomps.detail.features_heading"), cx))
                .child(
                    h_flex()
                        .flex_wrap()
                        .items_center()
                        .gap_1p5()
                        .children(visible.into_iter().map(|f| neutral_pill(f, cx)))
                        .when(hidden > 0, |row| {
                            let label = if self.expanded_features {
                                t("manage.recomps.detail.show_less")
                            } else {
                                t_args(
                                    "manage.recomps.detail.features_more",
                                    &[("count", &hidden.to_string())],
                                )
                            };
                            row.child(cap_btn_xs(
                                "recomp-detail-toggle-features",
                                CapsuleBtnVariant::Ghost,
                                None,
                                label,
                                cx.listener(|this, _, _, cx| {
                                    this.expanded_features = !this.expanded_features;
                                    cx.notify();
                                }),
                            ))
                        }),
                )
                .into_any_element(),
        )
    }

    pub(super) fn render_requirement_strip(
        &self,
        entry: &CatalogEntry,
        installed: bool,
        cx: &App,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let needs_text = entry.requirement_text().map(str::to_owned);
        let note_text = entry
            .player_note
            .as_deref()
            .filter(|s| !s.trim().is_empty());
        let append_note = |mut tip: String| {
            if let Some(note) = note_text {
                tip.push('\n');
                tip.push_str(note);
            }
            SharedString::from(tip)
        };
        let setup_pending = installed
            && recomp_store(cx).is_some_and(|s| s.pending_setup_apps().contains(entry.id.as_str()));

        let (req_icon, req_tone, req_title, req_subtitle, req_tip, show_rom_folders) =
            if setup_pending {
                (
                    IconName::TriangleAlert,
                    c.warning,
                    t("manage.recomps.badge.setup_needed"),
                    needs_text.map(SharedString::from),
                    t("manage.recomps.detail.setup_pending"),
                    true,
                )
            } else if let Some(copy) = self.detected_copy.as_ref() {
                let source = copy.source_badge();
                let path_str = copy.path.display().to_string();
                (
                    IconName::Check,
                    c.success,
                    t_args("manage.recomps.detail.copy_found", &[("source", &source)]),
                    Some(SharedString::from(path_str.clone())),
                    t_args(
                        "manage.recomps.badge.copy_detected_path",
                        &[("source", &source), ("path", &path_str)],
                    ),
                    false,
                )
            } else if let Some(req) = needs_text {
                let tip = append_note(
                    t_args("manage.recomps.detail.needs_body", &[("needs", &req)]).to_string(),
                );
                (
                    IconName::HardDrive,
                    c.warning,
                    t("manage.recomps.detail.needs_title"),
                    Some(SharedString::from(req)),
                    tip,
                    true,
                )
            } else {
                (
                    IconName::CircleCheck,
                    c.success,
                    t("manage.recomps.detail.standalone_title"),
                    None,
                    append_note(t("manage.recomps.detail.standalone_body").to_string()),
                    false,
                )
            };
        let req_title_fg = legible(req_tone, &[c.bg, c.secondary], TEXT_CONTRAST, cx);

        surface_inset(cx)
            .rounded(rems(0.8))
            .px_3()
            .py_2p5()
            .child(
                h_flex()
                    .items_center()
                    .gap_2p5()
                    .child(icon_halo(req_icon, req_tone, rems(1.75), cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(req_title_fg)
                                            .child(req_title),
                                    )
                                    .child(info_tip("recomp-detail-req", req_tip, cx)),
                            )
                            .when_some(req_subtitle, |inner, sub| {
                                inner.child(muted_xs(sub, cx).truncate())
                            }),
                    )
                    .when(show_rom_folders, |row| {
                        row.child(cap_btn_xs(
                            "recomp-detail-rom-folders",
                            CapsuleBtnVariant::Outline,
                            Some(IconName::FolderOpen),
                            t("manage.recomps.action.rom_folders"),
                            |_, w, cx| close_and_defer(w, cx, open_recomp_folders_dialog),
                        ))
                    }),
            )
            .into_any_element()
    }
}
