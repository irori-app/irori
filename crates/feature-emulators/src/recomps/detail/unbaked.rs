//! Lazy `unbaked.games` upstream project resolution section for [`RecompDetailDialog`].

use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, IntoElement, ParentElement as _, SharedString, Styled as _, Window,
    div, rems,
};
use irori_core::{GameId, Runner};
use irori_ui::components::CapsuleBtnVariant;
use irori_ui::i18n::t;
use irori_ui::store_ports::recomp::CatalogEntry;
use irori_ui::surface::surface_inset;
use irori_ui::theme::UiColors;
use irori_ui::web_url;

use crate::common::{cap_btn_xs, heading_xs, muted_sm, muted_xs};

use super::super::actions::{
    CardStatus, card_status, format_stars, host_playable, is_info_only, neutral_pill, recomp_store,
    trigger_one_click_install,
};
use super::{RecompDetailDialog, close_and_defer};

pub(super) enum UnbakedProjectsState {
    Idle,
    Loading(String),
    Loaded {
        slug: String,
        projects: Vec<CatalogEntry>,
    },
    Failed {
        slug: String,
        message: SharedString,
    },
}

impl RecompDetailDialog {
    pub(super) fn maybe_load_unbaked_projects(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let entry = self.current();
        let Some(slug) = entry
            .unbaked_slug
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        else {
            return;
        };
        if !is_info_only(&entry) {
            return;
        }
        let already = match &self.unbaked_state {
            UnbakedProjectsState::Loading(s)
            | UnbakedProjectsState::Loaded { slug: s, .. }
            | UnbakedProjectsState::Failed { slug: s, .. } => s == slug,
            UnbakedProjectsState::Idle => false,
        };
        if already {
            return;
        }
        let Some(store) = recomp_store(cx) else {
            return;
        };
        let slug_owned = slug.to_owned();
        let slug_req = slug_owned.clone();
        self.unbaked_state = UnbakedProjectsState::Loading(slug_owned.clone());
        cx.notify();

        let task = irori_ui::run(cx, async move {
            store.resolve_unbaked_projects(&slug_req).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            if let Err(e) = this.update(cx, |this, cx| {
                this.unbaked_state = match result {
                    Ok(projects) => UnbakedProjectsState::Loaded {
                        slug: slug_owned,
                        projects,
                    },
                    Err(e) => UnbakedProjectsState::Failed {
                        slug: slug_owned,
                        message: format!("{e:#}").into(),
                    },
                };
                cx.notify();
            }) {
                tracing::debug!(
                    "recomp detail dialog closed before unbaked projects loaded: {e:#}"
                );
            }
        })
        .detach();
    }

    pub(super) fn render_unbaked_projects_section(
        &self,
        entry: &CatalogEntry,
        cx: &App,
    ) -> Option<AnyElement> {
        let slug = entry.unbaked_slug.as_deref()?;
        if !is_info_only(entry) {
            return None;
        }
        let body: AnyElement = match &self.unbaked_state {
            UnbakedProjectsState::Idle => return None,
            UnbakedProjectsState::Loading(s) if s == slug => h_flex()
                .items_center()
                .gap_2()
                .py_2()
                .child(Spinner::new())
                .child(muted_sm(t("manage.recomps.detail.unbaked_loading"), cx))
                .into_any_element(),
            UnbakedProjectsState::Failed { slug: s, message } if s == slug => {
                muted_xs(message.clone(), cx).into_any_element()
            }
            UnbakedProjectsState::Loaded { slug: s, projects } if s == slug => {
                if projects.is_empty() {
                    muted_xs(t("manage.recomps.detail.unbaked_empty"), cx).into_any_element()
                } else {
                    v_flex()
                        .gap_1p5()
                        .children(
                            projects
                                .iter()
                                .enumerate()
                                .map(|(ix, proj)| render_project_row(ix, proj, cx)),
                        )
                        .into_any_element()
                }
            }
            _ => return None,
        };

        Some(
            v_flex()
                .gap_1p5()
                .child(heading_xs(t("manage.recomps.detail.unbaked_heading"), cx))
                .child(body)
                .into_any_element(),
        )
    }
}

fn render_project_row(ix: usize, proj: &CatalogEntry, cx: &App) -> AnyElement {
    let c = UiColors::of(cx);
    let installable = !proj.builds.is_empty() && host_playable(proj);
    let status = card_status(&proj.id, cx);
    let repo_url = proj.repo_url().and_then(|u| web_url(&u));

    let mut meta_parts: Vec<String> = Vec::new();
    for tag in proj.tags.iter().take(2) {
        if !tag.trim().is_empty() {
            meta_parts.push(tag.clone());
        }
    }
    if let Some(lic) = proj.license.as_deref().filter(|s| !s.trim().is_empty()) {
        meta_parts.push(lic.to_owned());
    }
    if let Some(stars) = proj.stars.filter(|&s| s > 0) {
        meta_parts.push(format_stars(stars));
    }
    let meta = (!meta_parts.is_empty()).then(|| SharedString::from(meta_parts.join(" · ")));
    let desc = proj.best_blurb().map(|s| SharedString::from(s.to_owned()));

    let mut trailing: Vec<AnyElement> = Vec::new();
    if let Some(url) = repo_url {
        trailing.push(
            irori_ui::components::CapsuleBtn {
                debug_id: Some(format!("unbaked-proj-repo-{ix}").into()),
                ..cap_btn_xs(
                    gpui_kit::ElementId::Name(format!("unbaked-proj-repo-{ix}").into()),
                    CapsuleBtnVariant::Outline,
                    Some(IconName::ExternalLink),
                    t("manage.recomps.action.repository"),
                    move |_, _, cx| cx.open_url(&url),
                )
            }
            .into_any_element(),
        );
    }
    if installable {
        let proj_id = GameId::new(Runner::Recomp, proj.id.clone());
        let proj_clone = proj.clone();
        let action_btn = match status {
            CardStatus::Installed => cap_btn_xs(
                gpui_kit::ElementId::Name(format!("unbaked-proj-play-{ix}").into()),
                CapsuleBtnVariant::Primary,
                Some(IconName::Play),
                t("manage.recomps.action.play"),
                move |_, w, cx| {
                    let gid = proj_id.clone();
                    close_and_defer(w, cx, move |w, cx| irori_ui::hooks::play_game(gid, w, cx));
                },
            ),
            CardStatus::Busy => irori_ui::components::CapsuleBtn {
                disabled: true,
                loading: true,
                ..cap_btn_xs(
                    gpui_kit::ElementId::Name(format!("unbaked-proj-busy-{ix}").into()),
                    CapsuleBtnVariant::Outline,
                    None,
                    t("manage.recomps.action.installing"),
                    |_, _, _| {},
                )
            },
            CardStatus::Available => irori_ui::components::CapsuleBtn {
                debug_id: Some(format!("unbaked-proj-install-{ix}").into()),
                ..cap_btn_xs(
                    gpui_kit::ElementId::Name(format!("unbaked-proj-install-{ix}").into()),
                    CapsuleBtnVariant::Primary,
                    Some(IconName::Download),
                    t("manage.recomps.action.install"),
                    move |_, w, cx| {
                        let entry = proj_clone.clone();
                        close_and_defer(w, cx, move |w, cx| {
                            trigger_one_click_install(entry, w, cx);
                        });
                    },
                )
            },
        };
        trailing.push(action_btn.into_any_element());
    }

    surface_inset(cx)
        .rounded(rems(0.75))
        .px_3()
        .py_2()
        .child(
            h_flex()
                .items_center()
                .gap_2p5()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_semibold()
                                        .text_color(c.fg)
                                        .truncate()
                                        .child(proj.name.clone()),
                                )
                                .when_some(meta, |row, m| row.child(neutral_pill(m, cx))),
                        )
                        .when_some(desc, |col, d| col.child(muted_xs(d, cx).truncate())),
                )
                .child(
                    h_flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap_1p5()
                        .children(trailing),
                ),
        )
        .into_any_element()
}
