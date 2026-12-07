//! Linux `vkBasalt` Vulkan post-processing panel: built-in effect strengths
//! (`CAS`, `FXAA`, `SMAA`, `DLS`), 1-click curated ReShade shader packs, a
//! searchable 2-column `.fx` toggle grid, live `vkBasalt.conf` sync, and the
//! shared unified Steam Launch Options bar.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::{
    AnyElement, AppContext as _, Context, ElementId, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, div, rems,
};
use irori_core::process::CancellationToken;
use irori_core::{GameId, Runner, VkBasaltSettings};
use irori_reshade::shader_packs::{SHADER_PACKS, ShaderPackId};
use irori_services::steam_launch_compose::SteamLaunchScope;
use irori_services::vkbasalt::VkBasaltStatus;
use irori_ui::backend;
use irori_ui::i18n::{t, t_args};

use crate::steam_launch_bar::render_steam_launch_bar;
use crate::widgets::{CAPSULE_RADIUS, group_panel};

pub struct VkBasaltPanel {
    id: GameId,
    status: Option<VkBasaltStatus>,
    loading: bool,
    installing_pack: Option<ShaderPackId>,
    search: Entity<InputState>,
    query: String,
    _sub: Subscription,
}

impl VkBasaltPanel {
    pub fn new(id: GameId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("settings.postfx.vkbasalt.search_fx"))
        });
        let sub = cx.subscribe_in(&search, window, |this, state, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                this.query = state.read(cx).value().to_string();
                cx.notify();
            }
        });
        Self {
            id,
            status: None,
            loading: false,
            installing_pack: None,
            search,
            query: String::new(),
            _sub: sub,
        }
    }

    pub(crate) fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.status.is_none() && !self.loading {
            self.reload(window, cx);
        }
    }

    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.loading = true;
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { Ok(b.vkbasalt_status().await) });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(status) = task.await else { return };
            this.update_in(cx, |this, _, cx| {
                this.loading = false;
                this.status = Some(status);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn update_settings(
        &mut self,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut VkBasaltSettings),
    ) {
        let b = backend(cx);
        let mut cur = b.settings.game(&self.id).vkbasalt;
        edit(&mut cur);
        b.settings
            .set_game_value(&self.id, "iroriVkBasalt", serde_json::to_value(&cur).ok());
        let gid = self.id.clone();
        let b2 = b.clone();
        b.spawn(async move {
            let _ = b2.sync_vkbasalt_config(Some(&gid), cur).await;
        });
        cx.notify();
    }

    fn install_pack(&mut self, pack: ShaderPackId, window: &mut Window, cx: &mut Context<Self>) {
        if self.installing_pack.is_some() {
            return;
        }
        self.installing_pack = Some(pack);
        let b = backend(cx);
        let progress: irori_core::install::ProgressSink = Arc::new(|_| {});
        let cancel = CancellationToken::new();
        let task = irori_ui::run(cx, async move {
            b.install_vkbasalt_shader_pack(pack, progress, cancel).await
        });
        let pack_name = pack.spec().name;
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            this.update_in(cx, |this, window, cx| {
                this.installing_pack = None;
                match res {
                    Ok(files) => {
                        window.push_notification(
                            Notification::success(t_args(
                                "settings.postfx.pack.installed_notice",
                                &[("name", pack_name), ("count", &files.to_string())],
                            )),
                            cx,
                        );
                        this.reload(window, cx);
                    }
                    Err(e) => {
                        window.push_notification(
                            Notification::error(format!("{e:#}"))
                                .title(t("settings.postfx.pack.install_failed")),
                            cx,
                        );
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn render_strength_row(
        &self,
        slug: &'static str,
        label: SharedString,
        current: u8,
        on_set: impl Fn(&mut Self, u8, &mut Context<Self>) + Copy + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let levels: [(SharedString, u8); 6] = [
            (t("settings.framegen.method.none"), 0),
            ("20%".into(), 20),
            ("40%".into(), 40),
            ("60%".into(), 60),
            ("80%".into(), 80),
            ("100%".into(), 100),
        ];
        h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(div().text_xs().font_semibold().child(label))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_1()
                    .children(levels.into_iter().map(|(text, val)| {
                        let active = current == val;
                        let id = ElementId::Name(format!("vkb-{slug}-{val}").into());
                        let btn = if active {
                            Button::new(id).primary()
                        } else {
                            Button::new(id).outline()
                        };
                        btn.xsmall()
                            .rounded(CAPSULE_RADIUS)
                            .label(text)
                            .on_click(cx.listener(move |this, _, _, cx| on_set(this, val, cx)))
                    })),
            )
            .into_any_element()
    }
}

impl Render for VkBasaltPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !cfg!(target_os = "linux") {
            return div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(t("settings.needs.linux"))
                .into_any_element();
        }
        let settings = backend(cx).settings.game(&self.id).vkbasalt;
        let (muted_fg, primary, border, secondary_bg, radius) = {
            let th = cx.theme();
            (
                th.muted_foreground,
                th.primary,
                th.border,
                th.secondary,
                th.radius,
            )
        };

        let status_tag = match &self.status {
            None => Tag::secondary().xsmall().outline().child("..."),
            Some(s) if s.availability.available && s.availability.via_mako => Tag::primary()
                .xsmall()
                .child(t("settings.postfx.vkbasalt.via_mako")),
            Some(s) if s.availability.available => Tag::primary()
                .xsmall()
                .child(t("settings.postfx.vkbasalt.ready")),
            Some(_) => Tag::danger()
                .xsmall()
                .child(t("settings.postfx.vkbasalt.missing")),
        };

        let shaders_dir = self
            .status
            .as_ref()
            .map(|s| s.shaders_dir.clone())
            .unwrap_or_else(|| irori_core::Paths::get().vkbasalt_shaders_dir());

        let header_card = group_panel(cx).p_4().child(
            h_flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w(rems(14.))
                        .gap_1()
                        .child(
                            h_flex()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_semibold()
                                        .child(SharedString::new_static("vkBasalt")),
                                )
                                .child(status_tag),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted_fg)
                                .child(t("settings.postfx.vkbasalt.subtitle")),
                        ),
                )
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Button::new("vkb-open-shaders")
                                .outline()
                                .small()
                                .rounded(CAPSULE_RADIUS)
                                .icon(IconName::FolderOpen)
                                .label(t("settings.postfx.open_shaders"))
                                .on_click(move |_, _, cx| cx.open_with_system(&shaders_dir)),
                        )
                        .child(
                            Switch::new("vkb-enabled")
                                .checked(settings.enabled)
                                .on_change(cx.listener(|this, on: &bool, _, cx| {
                                    this.update_settings(cx, |s| s.enabled = *on);
                                })),
                        ),
                ),
        );

        let builtins_card = group_panel(cx).p_4().child(
            v_flex()
                .w_full()
                .gap_2p5()
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(Icon::new(IconName::Sparkles).small().text_color(primary))
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .child(t("settings.postfx.vkbasalt.builtins")),
                        ),
                )
                .child(self.render_strength_row(
                    "cas",
                    t("settings.postfx.vkbasalt.effect.cas"),
                    settings.cas,
                    |this, v, cx| this.update_settings(cx, |s| s.cas = v),
                    cx,
                ))
                .child(self.render_strength_row(
                    "fxaa",
                    t("settings.postfx.vkbasalt.effect.fxaa"),
                    settings.fxaa,
                    |this, v, cx| this.update_settings(cx, |s| s.fxaa = v),
                    cx,
                ))
                .child(self.render_strength_row(
                    "smaa",
                    t("settings.postfx.vkbasalt.effect.smaa"),
                    settings.smaa,
                    |this, v, cx| this.update_settings(cx, |s| s.smaa = v),
                    cx,
                ))
                .child(self.render_strength_row(
                    "dls",
                    t("settings.postfx.vkbasalt.effect.dls"),
                    settings.dls,
                    |this, v, cx| this.update_settings(cx, |s| s.dls = v),
                    cx,
                )),
        );

        let installed_packs = self
            .status
            .as_ref()
            .map(|s| s.installed_packs.as_slice())
            .unwrap_or(&[]);
        let busy_pack = self.installing_pack;

        let packs_card = group_panel(cx).p_4().child(
            v_flex()
                .w_full()
                .gap_2p5()
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .child(t("settings.postfx.packs.title")),
                )
                .children(SHADER_PACKS.iter().map(|spec| {
                    let installed = installed_packs.contains(&spec.id);
                    let pack_id = spec.id;
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .rounded(radius)
                        .border_1()
                        .border_color(border)
                        .bg(secondary_bg.opacity(0.3))
                        .px_3()
                        .py_2()
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w(rems(12.))
                                .gap_0p5()
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_2()
                                        .child(div().text_xs().font_semibold().child(spec.name))
                                        .child(if installed {
                                            Tag::primary()
                                                .xsmall()
                                                .child(t("settings.postfx.pack.installed"))
                                        } else {
                                            Tag::secondary()
                                                .xsmall()
                                                .outline()
                                                .child(t("settings.postfx.pack.not_installed"))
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
                            Button::new(ElementId::Name(format!("vkb-pack-{}", spec.slug).into()))
                                .outline()
                                .xsmall()
                                .rounded(CAPSULE_RADIUS)
                                .label(if installed {
                                    t("settings.postfx.pack.reinstall")
                                } else {
                                    t("settings.postfx.pack.install")
                                })
                                .loading(busy_pack == Some(pack_id))
                                .disabled(busy_pack.is_some())
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.install_pack(pack_id, window, cx)
                                })),
                        )
                })),
        );

        let query = self.query.trim().to_ascii_lowercase();
        let all_fx: Vec<String> = self
            .status
            .as_ref()
            .map(|s| {
                s.fx_effects
                    .iter()
                    .filter(|n| query.is_empty() || n.to_ascii_lowercase().contains(&query))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        let half = all_fx.len().div_ceil(2);
        let (left_fx, right_fx) = all_fx.split_at(half.min(all_fx.len()));

        let make_fx_col = |items: &[String], col_ix: usize, cx: &mut Context<Self>| {
            v_flex()
                .flex_1()
                .min_w(rems(14.))
                .gap_1p5()
                .children(items.iter().enumerate().map(|(ix, name)| {
                    let active = settings.effects.iter().any(|e| e == name);
                    let effect_name = name.clone();
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .rounded(radius)
                        .border_1()
                        .border_color(if active {
                            primary.opacity(0.45)
                        } else {
                            border
                        })
                        .bg(if active {
                            primary.opacity(0.08)
                        } else {
                            secondary_bg.opacity(0.25)
                        })
                        .px_3()
                        .py_1p5()
                        .child(div().text_xs().truncate().child(name.clone()))
                        .child(
                            Switch::new(ElementId::Name(format!("vkb-fx-{col_ix}-{ix}").into()))
                                .checked(active)
                                .on_change(cx.listener(move |this, on: &bool, _, cx| {
                                    let n = effect_name.clone();
                                    let on = *on;
                                    this.update_settings(cx, |s| {
                                        s.effects.retain(|e| e != &n);
                                        if on {
                                            s.effects.push(n);
                                        }
                                    });
                                })),
                        )
                }))
        };

        let fx_card = group_panel(cx).p_4().child(
            v_flex()
                .w_full()
                .gap_3()
                .child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .child(t("settings.postfx.vkbasalt.fx_title")),
                        )
                        .child(
                            div()
                                .w(rems(16.))
                                .child(Input::new(&self.search).small().cleanable(true)),
                        ),
                )
                .child(if all_fx.is_empty() {
                    div()
                        .text_xs()
                        .text_color(muted_fg)
                        .child(t("settings.postfx.vkbasalt.fx_empty"))
                        .into_any_element()
                } else {
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_start()
                        .gap_3()
                        .child(make_fx_col(left_fx, 0, cx))
                        .child(make_fx_col(right_fx, 1, cx))
                        .into_any_element()
                }),
        );

        let steam_bar = (self.id.runner == Runner::Steam).then(|| {
            render_steam_launch_bar(
                "vkbasalt-steam",
                SteamLaunchScope::PerGame(self.id.clone()),
                &[],
                cx,
            )
        });

        v_flex()
            .id("vkbasalt-panel")
            .w_full()
            .gap_3()
            .child(header_card)
            .child(builtins_card)
            .child(packs_card)
            .child(fx_card)
            .children(steam_bar.flatten())
            .into_any_element()
    }
}
