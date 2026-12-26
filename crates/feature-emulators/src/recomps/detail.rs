//! Detail and version-switcher dialog for a grouped PC recompilation.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, IntoElement, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, rems,
};
use irori_core::{GameId, HostPlatform, InstallPlatform, Runner};
use irori_ui::art::art_store;
use irori_ui::components::{
    CapsuleBtn, CapsuleBtnVariant, ModalShellSpec, modal_footer, open_modal_shell,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::recomp::{CatalogEntry, CatalogSource, DetectedCopy};
use irori_ui::style::{TEXT_CONTRAST, legible};
use irori_ui::surface::{icon_halo, surface_inset};
use irori_ui::theme::UiColors;
use irori_ui::{Route, models, navigate, web_url};

use crate::common::{
    cap_btn, cap_btn_xs, heading_xs, info_tip, muted_sm, muted_xs, segmented_pill, segmented_track,
};

use super::actions::{badge_pill, inline_fav_button, is_recomp_favorite, neutral_pill};
use super::cards::cover_box;
use super::folders::open_recomp_folders_dialog;
use super::query::{
    build_facts_line, clean_why, collect_feature_chips, entry_rating, format_downloads,
    truncate_ellipsis,
};
use super::{
    CardStatus, DisplayGroup, card_status, compat_tag, format_stars, is_recomp_installed,
    recomp_store, trigger_one_click_install,
};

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
        RecompDetailDialog {
            group,
            origin_label,
            detected_copy,
            selected_ix: initial_ix,
            selected_source: None,
            expanded_desc: false,
            expanded_features: false,
            images: irori_ui::art::LruImageCache::new(12, cx),
            _subs: vec![
                cx.observe(&art, |_, _, cx| cx.notify()),
                cx.observe(&settings, |_, _, cx| cx.notify()),
            ],
        }
    });
    let (view_body, view_footer) = (view.clone(), view);
    let spec = ModalShellSpec {
        scroll: Some(("recomp-detail-scroll".into(), 42.0)),
        ..ModalShellSpec::new(title, 46.0)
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
    selected_source: Option<CatalogSource>,
    expanded_desc: bool,
    expanded_features: bool,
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

    fn current(&self) -> &CatalogEntry {
        self.all_variants()
            .get(self.selected_ix)
            .copied()
            .unwrap_or(self.group.primary.as_ref())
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
                let (short, cut) = truncate_ellipsis(text, 240);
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
                    .map(|s| SharedString::from(truncate_ellipsis(s, 210).0))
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

        let facts_line = build_facts_line(entry);
        let adds_line = entry
            .adds
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && raw_desc != Some(*s))
            .map(|adds| t_args("manage.recomps.detail.highlights", &[("adds", adds)]));

        h_flex()
            .gap_4()
            .items_start()
            .child(cover_box(
                entry,
                rems(8.),
                rems(10.5),
                true,
                cx.theme().radius_lg,
                window,
                cx,
            ))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .children(meta_pills),
                    )
                    .when_some(facts_line, |col, facts| col.child(muted_xs(facts, cx)))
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
                    }),
            )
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
                .child(segmented_track(cx).flex_wrap().children(
                    self.all_variants().into_iter().enumerate().map(|(ix, v)| {
                        let var_installed = is_recomp_installed(&v.id, cx);
                        let label = match (ix == 0, v.stars.filter(|&s| s > 0)) {
                            (true, Some(s)) => t_args(
                                "manage.recomps.detail.variant_rec_stars",
                                &[("name", &v.name), ("stars", &format_stars(s))],
                            ),
                            (true, None) => {
                                t_args("manage.recomps.detail.variant_rec", &[("name", &v.name)])
                            }
                            (false, Some(s)) => {
                                SharedString::from(format!("{} ({})", v.name, format_stars(s)))
                            }
                            (false, None) => SharedString::from(v.name.clone()),
                        };
                        segmented_pill(
                            ElementId::Name(format!("recomp-var-{ix}").into()),
                            ix == self.selected_ix,
                            c.primary,
                            cx,
                        )
                        .when(var_installed, |pill| {
                            pill.child(Icon::new(IconName::Check).xsmall().text_color(c.success))
                        })
                        .child(label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.selected_ix = ix;
                            this.selected_source = None;
                            this.expanded_desc = false;
                            this.expanded_features = false;
                            cx.notify();
                        }))
                    }),
                ))
                .into_any_element(),
        )
    }

    /// Host-playable distinct catalog sources for `entry` (`RecompLauncher`, `Quiver`),
    /// each paired with its best version string and verified flag.
    fn host_source_options(&self, entry: &CatalogEntry) -> Vec<(CatalogSource, String, bool)> {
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

    fn effective_source(&self, entry: &CatalogEntry) -> Option<CatalogSource> {
        let opts = self.host_source_options(entry);
        if let Some(sel) = self.selected_source
            && opts.iter().any(|(s, _, _)| *s == sel)
        {
            return Some(sel);
        }
        opts.first().map(|(s, _, _)| *s)
    }

    fn render_sources_section(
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

    fn render_features_section(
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

    fn render_requirement_strip(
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

    fn render_footer(&self, cx: &App) -> AnyElement {
        let entry = self.current().clone();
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
            CardStatus::Available => {
                let chosen_source = self.effective_source(&entry);
                cap_btn(
                    "recomp-detail-install",
                    CapsuleBtnVariant::Primary,
                    Some(IconName::Download),
                    t("manage.recomps.action.install"),
                    move |_, w, cx| {
                        let e = entry.clone();
                        close_and_defer(w, cx, move |w, cx| {
                            if let Some(src) = chosen_source
                                && let Some(store) = recomp_store(cx)
                            {
                                store.set_preferred_source(&e.id, src);
                            }
                            trigger_one_click_install(e, w, cx);
                        });
                    },
                )
            }
        };
        actions.push(cta.into_any_element());
        modal_footer(None, actions, cx)
    }
}

impl Render for RecompDetailDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entry = self.current().clone();
        let installed = is_recomp_installed(&entry.id, cx);
        v_flex()
            .image_cache(self.images.clone())
            .w_full()
            .gap_4()
            .pb_1()
            .pr_2()
            .child(self.render_hero_header(&entry, window, cx))
            .children(self.render_variants_section(&entry, cx))
            .children(self.render_sources_section(&entry, cx))
            .children(self.render_features_section(&entry, cx))
            .child(self.render_requirement_strip(&entry, installed, cx))
    }
}
