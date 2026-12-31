//! Detail and version-switcher dialog for a grouped PC recompilation.

mod sections;
mod unbaked;

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div, rems,
};
use irori_core::{GameId, Runner};
use irori_ui::art::art_store;
use irori_ui::components::{
    CapsuleBtn, CapsuleBtnVariant, ModalShellSpec, modal_footer, open_modal_shell,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::recomp::{CatalogEntry, DetectedCopy};
use irori_ui::theme::UiColors;
use irori_ui::{Route, models, navigate, web_url};

use crate::common::{
    cap_btn, cap_btn_xs, heading_xs, info_tip, muted_sm, muted_xs, scrim_overlay,
    tonal_pill_surface,
};

use super::actions::{
    badge_pill, inline_fav_button, is_info_only, is_recomp_favorite, neutral_pill,
};
use super::cards::render_art_or_monogram;
use super::query::{
    build_facts_line, clean_why, entry_rating, format_downloads, truncate_ellipsis,
};
use super::{
    CardStatus, DisplayGroup, card_status, compat_tag, format_stars, is_recomp_installed,
    recomp_store, trigger_one_click_install,
};
use unbaked::UnbakedProjectsState;

const MAX_FEATURE_CHIPS: usize = 8;

/// Open the detail and version-picker modal for a grouped title.
pub(crate) fn open_detail_dialog(
    group: DisplayGroup,
    origin_label: Option<String>,
    detected_copy: Option<DetectedCopy>,
    window: &mut Window,
    cx: &mut App,
) {
    crate::i18n::register();
    let title: SharedString = group.title.clone().into();
    let initial_ix = std::iter::once(&group.primary)
        .chain(group.alternatives.iter())
        .position(|v| is_recomp_installed(&v.id, cx))
        .unwrap_or(0);
    let view = cx.new(|cx| {
        let art = art_store(cx);
        let settings = models(cx).settings.clone();
        let mut dialog = RecompDetailDialog {
            group,
            origin_label,
            detected_copy,
            selected_ix: initial_ix,
            expanded_desc: false,
            expanded_features: false,
            unbaked_state: UnbakedProjectsState::Idle,
            images: irori_ui::art::LruImageCache::new(12, cx),
            _subs: vec![
                cx.observe(&art, |_, _, cx| cx.notify()),
                cx.observe(&settings, |_, _, cx| cx.notify()),
            ],
        };
        dialog.maybe_load_unbaked_projects(window, cx);
        dialog
    });
    let (view_body, view_footer) = (view.clone(), view);
    let spec = ModalShellSpec {
        scroll: Some(("recomp-detail-scroll".into(), 42.0)),
        ..ModalShellSpec::new(title, 52.0)
    };
    open_modal_shell(
        spec,
        Rc::new(move |_, _| view_body.clone().into_any_element()),
        Some(Rc::new(move |_, cx| view_footer.read(cx).render_footer(cx))),
        window,
        cx,
    );
}

fn close_and_defer(
    window: &mut Window,
    cx: &mut App,
    f: impl FnOnce(&mut Window, &mut App) + 'static,
) {
    window.close_dialog(cx);
    window.defer(cx, f);
}

struct RecompDetailDialog {
    group: DisplayGroup,
    origin_label: Option<String>,
    detected_copy: Option<DetectedCopy>,
    selected_ix: usize,
    expanded_desc: bool,
    expanded_features: bool,
    unbaked_state: UnbakedProjectsState,
    images: gpui_kit::Entity<irori_ui::art::LruImageCache>,
    _subs: Vec<Subscription>,
}

impl RecompDetailDialog {
    fn all_variants(&self) -> Vec<&CatalogEntry> {
        let mut out = Vec::with_capacity(1 + self.group.alternatives.len());
        out.push(self.group.primary.as_ref());
        out.extend(self.group.alternatives.iter().map(Arc::as_ref));
        out
    }

    fn current(&self) -> Arc<CatalogEntry> {
        if self.selected_ix == 0 {
            return Arc::clone(&self.group.primary);
        }
        self.group
            .alternatives
            .get(self.selected_ix - 1)
            .map(Arc::clone)
            .unwrap_or_else(|| Arc::clone(&self.group.primary))
    }

    fn render_hero_header(
        &self,
        entry: &CatalogEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let raw_desc = entry.best_description();
        let has_long_port_desc = entry
            .description
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty());
        let (desc, desc_truncated) = match raw_desc {
            Some(text) if self.expanded_desc => (Some(SharedString::from(text.to_owned())), true),
            Some(text) => {
                let (short, cut) = truncate_ellipsis(text, 175);
                (Some(SharedString::from(short)), cut)
            }
            None => (None, false),
        };
        let game_summary = (!has_long_port_desc)
            .then(|| {
                entry
                    .about
                    .as_ref()
                    .and_then(|a| a.summary.as_deref())
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && raw_desc != Some(*s))
                    .map(|s| SharedString::from(truncate_ellipsis(s, 135).0))
            })
            .flatten();

        let mut meta_pills: Vec<AnyElement> = Vec::new();
        if let Some(orig) = &self.origin_label {
            meta_pills.push(neutral_pill(orig.clone(), cx));
        }
        if let Some(tag) = compat_tag(entry, cx) {
            meta_pills.push(tag);
        }
        if entry.supports_steam_deck() {
            meta_pills.push(badge_pill(
                c.info,
                Some(IconName::Gamepad2),
                t("manage.recomps.badge.steam_deck"),
                cx,
            ));
        }
        let trailing_meta: [Option<SharedString>; 5] = [
            entry_rating(entry).map(|score| {
                t_args(
                    "manage.recomps.badge.igdb",
                    &[("score", &score.to_string())],
                )
            }),
            entry
                .version
                .as_deref()
                .or(entry.tag.as_deref())
                .filter(|s| !s.trim().is_empty())
                .map(|s| SharedString::from(s.to_owned())),
            entry
                .stars
                .filter(|&s| s > 0)
                .map(|s| SharedString::from(format_stars(s))),
            entry.downloads.filter(|&d| d > 0).map(|d| {
                t_args(
                    "manage.recomps.detail.downloads",
                    &[("count", &format_downloads(d))],
                )
            }),
            entry
                .license
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(|s| SharedString::from(s.to_owned())),
        ];
        meta_pills.extend(
            trailing_meta
                .into_iter()
                .flatten()
                .map(|label| neutral_pill(label, cx)),
        );
        for src in &entry.sources {
            meta_pills.push(neutral_pill(SharedString::new_static(src.label()), cx));
        }

        let facts_line = build_facts_line(entry);
        let adds_line = entry
            .adds
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && raw_desc != Some(*s))
            .map(|adds| t_args("manage.recomps.detail.highlights", &[("adds", adds)]));

        let art = entry
            .hero
            .as_deref()
            .or(entry.cover.as_deref())
            .or(entry.icon.as_deref());
        let banner = div()
            .relative()
            .w_full()
            .rounded(rems(0.85))
            .overflow_hidden()
            .bg(c.secondary)
            .child(
                div()
                    .absolute()
                    .right_0()
                    .top_0()
                    .bottom_0()
                    .w(gpui_kit::relative(0.6))
                    .child(render_art_or_monogram(
                        art,
                        &entry.name,
                        rems(30.),
                        720,
                        true,
                        window,
                        cx,
                    )),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .bottom_0()
                    .w(gpui_kit::relative(0.60))
                    .bg(c.secondary.opacity(0.94)),
            )
            .child(
                div()
                    .absolute()
                    .right_0()
                    .top_0()
                    .bottom_0()
                    .w(gpui_kit::relative(0.40))
                    .child(scrim_overlay(
                        90.,
                        c.secondary.opacity(0.94),
                        c.secondary.opacity(0.05),
                        1.,
                    )),
            )
            .child(
                v_flex()
                    .relative()
                    .w(gpui_kit::relative(0.60))
                    .p_3()
                    .gap_2()
                    .child(
                        div()
                            .text_xl()
                            .font_semibold()
                            .text_color(c.fg)
                            .child(entry.name.clone()),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .children(meta_pills),
                    )
                    .when_some(facts_line, |col, facts| col.child(muted_xs(facts, cx))),
            );
        v_flex()
            .gap_2()
            .child(banner)
            .when_some(adds_line, |col, adds| {
                col.child(div().text_xs().font_medium().text_color(c.fg).child(adds))
            })
            .when_some(desc, |col, text| {
                col.child(v_flex().gap_1().child(muted_sm(text, cx)).when(
                    desc_truncated,
                    |inner| {
                        let label = if self.expanded_desc {
                            t("manage.recomps.detail.show_less")
                        } else {
                            t("manage.recomps.detail.show_more")
                        };
                        inner.child(h_flex().child(cap_btn_xs(
                            "recomp-detail-toggle-desc",
                            CapsuleBtnVariant::Ghost,
                            None,
                            label,
                            cx.listener(|this, _, _, cx| {
                                this.expanded_desc = !this.expanded_desc;
                                cx.notify();
                            }),
                        )))
                    },
                ))
            })
            .when_some(game_summary, |col, summary| {
                col.child(muted_xs(summary, cx))
            })
            .into_any_element()
    }

    fn render_variants_section(
        &self,
        entry: &CatalogEntry,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.group.alternatives.is_empty() {
            return None;
        }
        let c = UiColors::of(cx);
        let variant_note: Option<SharedString> = if self.selected_ix == 0 {
            self.group.why.as_deref().and_then(clean_why).map(|why| {
                t_args(
                    "manage.recomps.detail.recommended_why",
                    &[("name", &self.group.primary.name), ("why", &why)],
                )
            })
        } else {
            Some(t_args(
                "manage.recomps.detail.alternative_selected",
                &[
                    ("selected", &entry.name),
                    ("recommended", &self.group.primary.name),
                ],
            ))
        };
        Some(
            v_flex()
                .gap_2()
                .child(
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .child(heading_xs(t("manage.recomps.detail.versions_heading"), cx))
                        .when_some(variant_note, |row, note| {
                            row.child(info_tip("recomp-detail-variant-note", note, cx))
                        }),
                )
                .child(h_flex().w_full().gap_2().flex_wrap().children(
                    self.all_variants().into_iter().enumerate().map(|(ix, v)| {
                        let var_installed = is_recomp_installed(&v.id, cx);
                        let stats = v
                            .version
                            .as_deref()
                            .or(v.tag.as_deref())
                            .filter(|s| !s.trim().is_empty())
                            .map(str::to_owned)
                            .into_iter()
                            .chain(v.stars.filter(|&s| s > 0).map(format_stars))
                            .collect::<Vec<_>>()
                            .join(" · ");
                        tonal_pill_surface(
                            ElementId::Name(format!("recomp-var-{ix}").into()),
                            ix == self.selected_ix,
                            c.primary,
                            cx,
                        )
                        .debug_selector(move || format!("recomp-var-{ix}"))
                        .flex_1()
                        .min_w(rems(19.))
                        .rounded(rems(0.75))
                        .py_3()
                        .px_3()
                        .justify_start()
                        .child(
                            div()
                                .flex_shrink_0()
                                .size(rems(0.85))
                                .rounded_full()
                                .border_1()
                                .border_color(if ix == self.selected_ix {
                                    c.primary
                                } else {
                                    c.muted
                                })
                                .when(ix == self.selected_ix, |d| d.bg(c.primary)),
                        )
                        .when(var_installed, |pill| {
                            pill.child(Icon::new(IconName::Check).xsmall().text_color(c.success))
                        })
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_1()
                                .child(
                                    div()
                                        .font_semibold()
                                        .text_color(c.fg)
                                        .truncate()
                                        .child(v.name.clone()),
                                )
                                .when(!stats.is_empty(), |col| {
                                    col.child(muted_xs(stats, cx).truncate())
                                }),
                        )
                        .when(ix == 0, |row| {
                            row.child(badge_pill(
                                c.primary,
                                None,
                                t("manage.recomps.detail.recommended"),
                                cx,
                            ))
                        })
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.selected_ix = ix;
                            this.expanded_desc = false;
                            this.expanded_features = false;
                            this.maybe_load_unbaked_projects(w, cx);
                            w.refresh();
                            cx.notify();
                        }))
                    }),
                ))
                .into_any_element(),
        )
    }

    /// Features list and requirement strip live in `detail/sections.rs`.
    fn render_footer(&self, cx: &App) -> AnyElement {
        let entry = self.current();
        let installed = is_recomp_installed(&entry.id, cx);
        let status = card_status(&entry.id, cx);
        let repo_url = entry.repo_url().and_then(|u| web_url(&u));
        let install_dir = installed
            .then(|| recomp_store(cx).and_then(|s| s.install_dir(&entry.id)))
            .flatten();
        let id = GameId::new(Runner::Recomp, entry.id.clone());
        let is_fav = is_recomp_favorite(&self.group.primary.id, cx);

        let mut actions: Vec<AnyElement> = vec![
            inline_fav_button(
                "recomp-detail-fav".into(),
                self.group.primary.id.clone(),
                is_fav,
                true,
                false,
                cx,
            )
            .into_any_element(),
        ];
        if let Some(url) = repo_url {
            actions.push(
                cap_btn(
                    "recomp-detail-repo",
                    CapsuleBtnVariant::Outline,
                    Some(IconName::ExternalLink),
                    t("manage.recomps.detail.source_repo"),
                    move |_, _, cx| cx.open_url(&url),
                )
                .into_any_element(),
            );
        }
        if let Some((src, url)) = entry
            .source_links
            .iter()
            .find(|(s, _)| *s == irori_ui::store_ports::recomp::CatalogSource::Unbaked)
            .and_then(|(s, u)| web_url(u).map(|w| (*s, w)))
        {
            actions.push(
                cap_btn(
                    "recomp-detail-unbaked",
                    CapsuleBtnVariant::Outline,
                    Some(IconName::ExternalLink),
                    SharedString::new_static(src.label()),
                    move |_, _, cx| cx.open_url(&url),
                )
                .into_any_element(),
            );
        }
        if entry.soon && !installed {
            actions.push(badge_pill(
                UiColors::of(cx).warning,
                Some(IconName::Clock),
                t("manage.recomps.badge.coming_soon"),
                cx,
            ));
            return modal_footer(None, actions, cx);
        }
        if is_info_only(&entry) && !installed {
            actions.push(badge_pill(
                UiColors::of(cx).info,
                Some(IconName::Info),
                t("manage.recomps.badge.directory"),
                cx,
            ));
            return modal_footer(None, actions, cx);
        }
        if let Some(dir) = install_dir {
            actions.push(
                cap_btn(
                    "recomp-detail-folder",
                    CapsuleBtnVariant::Outline,
                    Some(IconName::FolderOpen),
                    t("manage.recomps.menu.open_folder"),
                    move |_, _, cx| cx.reveal_path(&dir),
                )
                .into_any_element(),
            );
        }
        let id_aux = id.clone();
        let (aux_id, aux_icon, aux_label) = if installed {
            (
                "recomp-detail-open-page",
                IconName::Gamepad2,
                t("manage.recomps.detail.open_page"),
            )
        } else {
            (
                "recomp-detail-options",
                IconName::SlidersHorizontal,
                t("manage.recomps.detail.install_options"),
            )
        };
        actions.push(
            cap_btn(
                aux_id,
                CapsuleBtnVariant::Outline,
                Some(aux_icon),
                aux_label,
                move |_, w, cx| {
                    let gid = id_aux.clone();
                    close_and_defer(w, cx, move |w, cx| {
                        if installed {
                            navigate(Route::Game(gid), cx);
                        } else {
                            irori_ui::hooks::install_game(gid, w, cx);
                        }
                    });
                },
            )
            .into_any_element(),
        );

        let cta = match status {
            CardStatus::Installed => cap_btn(
                "recomp-detail-play",
                CapsuleBtnVariant::Primary,
                Some(IconName::Play),
                t("manage.recomps.action.play"),
                move |_, w, cx| {
                    let gid = id.clone();
                    close_and_defer(w, cx, move |w, cx| irori_ui::hooks::play_game(gid, w, cx));
                },
            ),
            CardStatus::Busy => CapsuleBtn {
                disabled: true,
                loading: true,
                ..CapsuleBtn::outline("recomp-detail-busy", t("manage.recomps.action.installing"))
            },
            CardStatus::Available => cap_btn(
                "recomp-detail-install",
                CapsuleBtnVariant::Primary,
                Some(IconName::Download),
                t("manage.recomps.action.install"),
                move |_, w, cx| {
                    let e = entry.as_ref().clone();
                    close_and_defer(w, cx, move |w, cx| {
                        trigger_one_click_install(e, w, cx);
                    });
                },
            ),
        };
        actions.push(cta.into_any_element());
        modal_footer(None, actions, cx)
    }
}

impl Render for RecompDetailDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entry = self.current();
        let installed = is_recomp_installed(&entry.id, cx);
        v_flex()
            .image_cache(self.images.clone())
            .w_full()
            .gap_3()
            .pb_1()
            .pr_2()
            .child(self.render_hero_header(&entry, window, cx))
            .children(self.render_variants_section(&entry, cx))
            .children(self.render_unbaked_projects_section(&entry, cx))
            .children(self.render_features_section(&entry, cx))
            .when((!entry.soon && !is_info_only(&entry)) || installed, |col| {
                col.child(self.render_requirement_strip(&entry, installed, cx))
            })
    }
}
