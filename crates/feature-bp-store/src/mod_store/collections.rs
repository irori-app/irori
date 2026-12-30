//! Gamepad-first Nexus Mods Collections browser and 1-click Premium install
//! sheet for Big Picture (with explicit Desktop-required notice for Free
//! accounts or unmatched FOMOD prompts).

use gpui_kit::assets::IconName;
use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_services_mods::ModsServiceExt as _;
use irori_services_mods::{CollectionItem, CollectionSummary};
use irori_ui::components::art_img;
use irori_ui::i18n::{t, t_args};

use super::ModStoreState;
use super::types::{ModOverlaySheet, ModStoreFocus, is_ultrawide};
use crate::BpStoreView;
use crate::mod_store_detail::format_count;
use irori_ui::gamepad::GamepadInput;
use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::layout::Metrics;
use irori_ui_bigpicture::nav_sound::Cue;
use irori_ui_bigpicture::row_helpers::{
    bp_art_box, bp_card_shell, bp_centered_overlay, bp_dialog_btn, bp_muted, bp_muted_xs,
    bp_subtext, bp_tag, bp_title, bp_v_box,
};
use irori_ui_bigpicture::tab_rail::{bp_modal_surface, bp_status_banner};

impl BpStoreView {
    pub(super) fn render_collection_card(
        &self,
        summary: &CollectionSummary,
        item_ix: usize,
        focused: bool,
        ms: &ModStoreState,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let art = summary
            .image
            .as_deref()
            .filter(|s| !s.is_empty())
            .and_then(|url| art_img(url, 320, false, cx));
        let meta = format!(
            "{} · {} · ★ {}",
            summary.author,
            t_args(
                "bigpicture.mods.collections.mod_count",
                &[("count", &summary.mods.to_string())],
            ),
            format_count(summary.endorsements),
        );
        let badge_label = if ms.nexus_is_premium {
            t("bigpicture.mods.collections.one_click")
        } else {
            t("bigpicture.mods.collections.desktop_badge")
        };
        let summary_click = summary.clone();
        bp_card_shell(
            SharedString::from(format!("bp-coll-{}", summary.slug)),
            focused,
            c,
        )
        .overflow_hidden()
        .child(
            bp_art_box(
                art,
                IconName::Package,
                c.muted_foreground,
                c.foreground.opacity(0.06),
                rems(0.0),
            )
            .relative()
            .w_full()
            .h(rems(7.2))
            .child(
                bp_tag(
                    badge_label,
                    if ms.nexus_is_premium {
                        c.primary
                    } else {
                        c.background.opacity(0.84)
                    },
                    if ms.nexus_is_premium {
                        c.primary_foreground
                    } else {
                        c.foreground
                    },
                )
                .absolute()
                .top_2()
                .right_2(),
            ),
        )
        .child(
            v_flex()
                .w_full()
                .p_3()
                .gap_1()
                .child(
                    div()
                        .text_base()
                        .font_semibold()
                        .text_color(c.foreground)
                        .min_w_0()
                        .truncate()
                        .child(summary.name.clone()),
                )
                .child(bp_subtext(meta.into(), c.muted_foreground)),
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            this.with_mod_store(|ms| {
                ms.focus = ModStoreFocus::Mods;
                ms.ix = item_ix;
                ms.sheet = Some(ModOverlaySheet::CollectionAction {
                    summary: summary_click.clone(),
                    ix: 0,
                    desktop_notice: None,
                });
            });
            this.emit_cue(Cue::Confirm, cx);
            this.refocus(window, cx);
            cx.notify();
        }))
        .into_any_element()
    }

    pub(super) fn collection_sheet_input(
        &mut self,
        input: GamepadInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((summary, cur, desktop_notice, is_premium)) =
            self.mod_store.as_ref().and_then(|ms| match &ms.sheet {
                Some(ModOverlaySheet::CollectionAction {
                    summary,
                    ix,
                    desktop_notice,
                }) => Some((
                    summary.clone(),
                    *ix,
                    desktop_notice.clone(),
                    ms.nexus_is_premium,
                )),
                _ => None,
            })
        else {
            return false;
        };

        let can_install = is_premium && desktop_notice.is_none();
        match input {
            GamepadInput::Left | GamepadInput::Up | GamepadInput::Right | GamepadInput::Down
                if can_install =>
            {
                let target = usize::from(matches!(input, GamepadInput::Right | GamepadInput::Down));
                self.with_mod_store(|ms| {
                    ms.sheet = Some(ModOverlaySheet::CollectionAction {
                        summary,
                        ix: target,
                        desktop_notice,
                    });
                });
                self.emit_cue(if cur == target { Cue::Bump } else { Cue::Move }, cx);
            }
            GamepadInput::Confirm if can_install && cur == 1 => {
                self.emit_cue(Cue::Confirm, cx);
                self.bp_install_collection(summary, window, cx);
            }
            GamepadInput::Confirm | GamepadInput::Back | GamepadInput::Menu => {
                self.with_mod_store(|ms| ms.sheet = None);
                self.emit_cue(Cue::Back, cx);
            }
            _ => {}
        }
        cx.notify();
        true
    }

    fn bp_install_collection(
        &mut self,
        summary: CollectionSummary,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(game_id) = self.current_mod_game_id() else {
            return;
        };
        let b = irori_ui::backend(cx);
        let slug = summary.slug.clone();
        let gid = game_id.clone();
        let task = irori_ui::run(cx, async move {
            let preview = b
                .collection_preview(
                    &gid,
                    &slug,
                    None,
                    irori_core::cmd_spec::CancellationToken::new(),
                )
                .await?;
            let create_profile = preview.has_existing_mods;
            let run = b.start_collection_run(
                &gid,
                std::sync::Arc::new(preview),
                std::collections::HashSet::new(),
                create_profile,
            );
            Ok::<_, anyhow::Error>(run)
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            match res {
                Ok(run) => {
                    // Watch for unmatched FOMOD prompts or manual downloads and
                    // surface a clear Desktop-required notice in Big Picture.
                    let mut seen = run.version();
                    loop {
                        let items = run.items();
                        let needs_desktop = items.iter().any(|it| {
                            matches!(
                                it,
                                CollectionItem::NeedsChoice(_)
                                    | CollectionItem::NeedsLink { .. }
                                    | CollectionItem::NeedsFile { .. }
                            )
                        });
                        if needs_desktop {
                            let _ok = this.update_in(cx, |this, _, cx| {
                                this.with_mod_store(|ms| {
                                    ms.sheet = Some(ModOverlaySheet::CollectionAction {
                                        summary: summary.clone(),
                                        ix: 0,
                                        desktop_notice: Some(t(
                                            "bigpicture.mods.collections.desktop_fomod_notice",
                                        )),
                                    });
                                });
                                cx.notify();
                            });
                            break;
                        }
                        if run.is_finished() {
                            let _ok = this.update_in(cx, |this, _, cx| {
                                this.with_mod_store(|ms| ms.sheet = None);
                                this.reload_mod_store(cx);
                                cx.notify();
                            });
                            break;
                        }
                        seen = run.wait_change(seen).await;
                    }
                }
                Err(err) => {
                    let msg = SharedString::from(format!("{err:#}"));
                    let _ok = this.update_in(cx, |this, _, cx| {
                        this.with_mod_store(|ms| {
                            ms.sheet = Some(ModOverlaySheet::CollectionAction {
                                summary: summary.clone(),
                                ix: 0,
                                desktop_notice: Some(msg),
                            });
                        });
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    pub(super) fn render_collection_sheet(
        &self,
        ms: &ModStoreState,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(ModOverlaySheet::CollectionAction {
            summary,
            ix: cur,
            desktop_notice,
        }) = ms.sheet.as_ref()
        else {
            return div().into_any_element();
        };
        let cur = *cur;
        let desktop_notice = desktop_notice.as_ref();
        let wide = is_ultrawide(m);
        let sheet_w = if wide {
            62.0_f32.min((m.width - 4.0).max(36.0))
        } else {
            36.0_f32.min((m.width - 3.0).max(24.0))
        };
        let can_install = ms.nexus_is_premium && desktop_notice.is_none();
        let notice_text: Option<SharedString> = if let Some(n) = desktop_notice {
            Some(n.clone())
        } else if !ms.nexus_is_premium {
            Some(t("bigpicture.mods.collections.desktop_free_notice"))
        } else {
            None
        };

        let art = summary
            .image
            .as_deref()
            .filter(|s| !s.is_empty())
            .and_then(|url| art_img(url, 360, false, cx));

        let info = v_flex()
            .flex_1()
            .min_w_0()
            .gap_2()
            .child(bp_title(summary.name.clone().into(), c).font_bold())
            .child(bp_muted_xs(
                format!(
                    "{} · {} · ★ {}",
                    summary.author,
                    t_args(
                        "bigpicture.mods.collections.mod_count",
                        &[("count", &summary.mods.to_string())],
                    ),
                    format_count(summary.endorsements),
                )
                .into(),
                c,
            ))
            .when(!summary.summary.trim().is_empty(), |d| {
                d.child(bp_muted(summary.summary.clone().into(), c))
            });

        let actions = {
            let summary_ok = summary.clone();
            let mut row = h_flex().w_full().gap_2p5().child(bp_dialog_btn(
                "bp-coll-close",
                t("bigpicture.hint.back"),
                !can_install || cur == 0,
                false,
                c,
                Box::new(cx.listener(|this, _, window, cx| {
                    this.with_mod_store(|ms| ms.sheet = None);
                    this.emit_cue(Cue::Back, cx);
                    this.refocus(window, cx);
                    cx.notify();
                })),
            ));
            if can_install {
                row = row.child(bp_dialog_btn(
                    "bp-coll-install",
                    t("bigpicture.mods.collections.install_cta"),
                    cur == 1,
                    false,
                    c,
                    Box::new(cx.listener(move |this, _, window, cx| {
                        this.emit_cue(Cue::Confirm, cx);
                        this.bp_install_collection(summary_ok.clone(), window, cx);
                        this.refocus(window, cx);
                    })),
                ));
            }
            row
        };

        let body: AnyElement = if wide {
            h_flex()
                .w_full()
                .gap_4()
                .items_start()
                .child(
                    bp_art_box(
                        art,
                        IconName::Package,
                        c.muted_foreground,
                        c.foreground.opacity(0.06),
                        rems(0.75),
                    )
                    .w(rems(16.0))
                    .h(rems(10.0))
                    .flex_shrink_0(),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_3()
                        .child(info)
                        .when_some(notice_text, |d, msg| {
                            d.child(bp_status_banner(IconName::Info, c.primary, msg, None, c))
                        })
                        .child(actions),
                )
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .gap_3()
                .child(info)
                .when_some(notice_text, |d, msg| {
                    d.child(bp_status_banner(IconName::Info, c.primary, msg, None, c))
                })
                .child(actions)
                .into_any_element()
        };

        let sheet = bp_v_box(
            1.05,
            bp_modal_surface(c, 0.97, 0.98, cx),
            c.foreground.opacity(0.14),
        )
        .id("bp-mod-collection-sheet")
        .debug_selector(|| "bp-mod-collection-sheet".into())
        .role(Role::Dialog)
        .w(rems(sheet_w))
        .p_6()
        .gap_4()
        .shadow_2xl()
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(body);

        div()
            .absolute()
            .inset_0()
            .bg(c.background.opacity(0.62))
            .child(bp_centered_overlay(
                "bp-mod-collection-in",
                sheet.into_any_element(),
            ))
            .into_any_element()
    }
}
