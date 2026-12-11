//! Interactive FOMOD installer dialog inside `Stores > Mods`, allowing mods
//! with FOMOD configuration wizards (from Nexus downloads or local archives)
//! to complete installation without leaving the Mod Store.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::radio::Radio;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, InteractiveElement as _,
    IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement as _, Styled,
    StyledImage as _, Subscription, WeakEntity, Window, div, rems,
};
use irori_services::FomodPrompt;
use irori_services::mod_fomod::{Choices, GroupKind, ModuleConfig, PluginType};
use irori_ui::art::{LruImageCache, art_store};
use irori_ui::components::{art_img_path, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::{hairline_color, hover_wash, icon_halo, surface_inset};
use irori_ui::{backend, run};

use crate::common::notify_success;

use super::{ModStoreSection, ui};

/// Open the multi-step FOMOD installer wizard in a centered dialog.
pub(super) fn open_fomod_dialog(
    prompt: FomodPrompt,
    section: WeakEntity<ModStoreSection>,
    window: &mut Window,
    cx: &mut App,
) {
    let token = prompt.token;
    let title: SharedString = prompt.mod_name.clone().into();
    let wizard = cx.new(|cx| Wizard::new(prompt, section, cx));
    window.open_dialog(cx, move |dialog, window, _| {
        dialog
            .title(title.clone())
            .w(window.rem_size() * 50.)
            .on_close(move |_, _, cx| backend(cx).cancel_fomod(token))
            .child(wizard.clone())
    });
}

struct Wizard {
    prompt: FomodPrompt,
    section: WeakEntity<ModStoreSection>,
    choices: Choices,
    step: usize,
    seen: Vec<bool>,
    focused: Option<(usize, usize)>,
    installing: bool,
    images: Entity<LruImageCache>,
    _art: Subscription,
}

impl Wizard {
    fn new(
        prompt: FomodPrompt,
        section: WeakEntity<ModStoreSection>,
        cx: &mut Context<Self>,
    ) -> Self {
        let p = prompt.clone();
        let choices = prompt.config.default_choices(&|f| p.file_state(f));
        let steps = prompt.config.steps.len();
        let store = art_store(cx);
        let _art = cx.observe(&store, |_, _, cx| cx.notify());
        let mut this = Self {
            prompt,
            section,
            choices,
            step: 0,
            seen: vec![false; steps],
            focused: None,
            installing: false,
            images: LruImageCache::new(16, cx),
            _art,
        };
        this.step = this.next_visible(0).unwrap_or(0);
        this.visit();
        this
    }

    fn config(&self) -> &ModuleConfig {
        &self.prompt.config
    }

    fn visible(&self, step: usize) -> bool {
        let p = &self.prompt;
        self.config()
            .step_visible(step, &self.choices, &|f| p.file_state(f))
    }

    fn next_visible(&self, from: usize) -> Option<usize> {
        (from..self.config().steps.len()).find(|s| self.visible(*s))
    }

    fn previous_visible(&self) -> Option<usize> {
        (0..self.step).rev().find(|s| self.visible(*s))
    }

    fn visit(&mut self) {
        let step = self.step;
        if self.seen.get(step).copied().unwrap_or(true) {
            return;
        }
        let p = self.prompt.clone();
        let picks = self
            .config()
            .default_step(step, &self.choices, &|f| p.file_state(f));
        if let Some(slot) = self.choices.0.get_mut(step) {
            *slot = picks;
        }
        self.seen[step] = true;
        self.focused = None;
    }

    fn step_valid(&self) -> bool {
        self.config().steps.get(self.step).is_none_or(|s| {
            (0..s.groups.len()).all(|g| self.config().group_valid(self.step, g, &self.choices))
        })
    }

    fn toggle(&mut self, group: usize, plugin: usize, on: bool, cx: &mut Context<Self>) {
        let Some(kind) = self
            .config()
            .steps
            .get(self.step)
            .and_then(|s| s.groups.get(group))
            .map(|g| g.kind)
        else {
            return;
        };
        let step = self.step;
        let Some(picks) = self.choices.0.get_mut(step).and_then(|s| s.get_mut(group)) else {
            return;
        };
        match kind {
            GroupKind::All => {}
            k if k.single() => {
                for (i, p) in picks.iter_mut().enumerate() {
                    *p = i == plugin && (on || k == GroupKind::ExactlyOne);
                }
            }
            _ => {
                if let Some(p) = picks.get_mut(plugin) {
                    *p = on;
                }
            }
        }
        for seen in self.seen.iter_mut().skip(step + 1) {
            *seen = false;
        }
        self.focused = Some((group, plugin));
        cx.notify();
    }

    fn go_next(&mut self, cx: &mut Context<Self>) {
        if let Some(next) = self.next_visible(self.step + 1) {
            self.step = next;
            self.visit();
            cx.notify();
        }
    }

    fn go_back(&mut self, cx: &mut Context<Self>) {
        if let Some(prev) = self.previous_visible() {
            self.step = prev;
            self.focused = None;
            cx.notify();
        }
    }

    fn install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for step in 0..self.config().steps.len() {
            if !self.seen[step] && self.visible(step) {
                let saved = self.step;
                self.step = step;
                self.visit();
                self.step = saved;
            }
        }
        self.installing = true;
        cx.notify();
        let b = backend(cx).clone();
        let (token, choices) = (self.prompt.token, self.choices.clone());
        let section = self.section.clone();
        let task = run(cx, async move { b.finish_fomod(token, choices).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.installing = false;
                match result {
                    Ok(name) => {
                        window.close_dialog(cx);
                        notify_success(
                            t_args("manage.mod_store.installed_one", &[("name", name.as_str())]),
                            window,
                            cx,
                        );
                        let _ = section.update(cx, |s, cx| {
                            s.waiting_nxm = None;
                            s.load_installed(window, cx);
                            s.load_configs(window, cx);
                            cx.notify();
                        });
                    }
                    Err(e) => ui::push_error_toast(&e, window, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn render_preview(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let step = self.config().steps.get(self.step);
        let (group, plugin) = self
            .focused
            .or_else(|| {
                let s = step?;
                s.groups.iter().enumerate().find_map(|(g, group)| {
                    (0..group.plugins.len())
                        .find(|p| self.choices.is_chosen(self.step, g, *p))
                        .map(|p| (g, p))
                })
            })
            .unwrap_or((0, 0));
        let plugin = step
            .and_then(|s| s.groups.get(group))
            .and_then(|g| g.plugins.get(plugin));
        let preview_px = physical_width(rems(18.), window);
        let image = plugin
            .and_then(|p| p.image.as_deref())
            .or(self.config().image.as_deref())
            .and_then(|path| self.prompt.image(path))
            .and_then(|path| art_img_path(path, preview_px, false, cx));
        let theme = cx.theme();
        let hairline = hairline_color(cx);
        surface_inset(cx)
            .w(rems(18.5))
            .flex_shrink_0()
            .p_3()
            .child(
                v_flex()
                    .w_full()
                    .gap_3()
                    .child(
                        div()
                            .w_full()
                            .h(rems(10.5))
                            .rounded(theme.radius)
                            .overflow_hidden()
                            .border_1()
                            .border_color(hairline)
                            .bg(theme.secondary)
                            .child(match image {
                                Some(img) => img
                                    .size_full()
                                    .object_fit(gpui_kit::ObjectFit::Cover)
                                    .into_any_element(),
                                None => div()
                                    .size_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        Icon::new(IconName::Image)
                                            .large()
                                            .text_color(theme.muted_foreground),
                                    )
                                    .into_any_element(),
                            }),
                    )
                    .when_some(plugin, |col, p| {
                        col.child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .text_color(theme.foreground)
                                .child(p.name.clone()),
                        )
                        .child(
                            div()
                                .id("mod-store-fomod-description")
                                .max_h(rems(11.5))
                                .overflow_y_scrollbar()
                                .text_xs()
                                .line_height(rems(1.3))
                                .text_color(theme.muted_foreground)
                                .child(if p.description.is_empty() {
                                    t("manage.mod_store.fomod.no_description").to_string()
                                } else {
                                    p.description.clone()
                                }),
                        )
                    }),
            )
            .into_any_element()
    }

    fn render_groups(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let hairline = hairline_color(cx);
        let hover = hover_wash(cx);
        let primary = theme.primary;
        let info = theme.info;
        let warning = theme.warning;
        let p = self.prompt.clone();
        let flags = self
            .config()
            .flags_before(self.step, &self.choices, &|f| p.file_state(f));
        let Some(step) = self.config().steps.get(self.step).cloned() else {
            return div().into_any_element();
        };
        let mut col = v_flex().gap_4();
        for (g, group) in step.groups.iter().enumerate() {
            let rule = match group.kind {
                GroupKind::ExactlyOne => t("manage.mod_store.fomod.pick_one"),
                GroupKind::AtMostOne => t("manage.mod_store.fomod.pick_one_or_none"),
                GroupKind::AtLeastOne => t("manage.mod_store.fomod.pick_some"),
                GroupKind::All => t("manage.mod_store.fomod.all"),
                GroupKind::Any => t("manage.mod_store.fomod.pick_any"),
            };
            let mut options = v_flex().gap_1p5();
            for (ix, plugin) in group.plugins.iter().enumerate() {
                let kind = ModuleConfig::plugin_type(plugin, &flags, &|f| p.file_state(f));
                let chosen = self.choices.is_chosen(self.step, g, ix);
                let focused = self.focused == Some((g, ix));
                let locked = group.kind == GroupKind::All
                    || kind == PluginType::Required
                    || kind == PluginType::NotUsable;
                let label: SharedString = plugin.name.clone().into();
                let id = ElementId::Name(format!("ms-fomod-{}-{g}-{ix}", self.step).into());
                let control: AnyElement = if group.kind.single() {
                    Radio::new(id)
                        .label(label)
                        .checked(chosen)
                        .disabled(locked)
                        .on_click(
                            cx.listener(move |this, on: &bool, _, cx| this.toggle(g, ix, *on, cx)),
                        )
                        .into_any_element()
                } else {
                    Checkbox::new(id)
                        .label(label)
                        .checked(chosen)
                        .disabled(locked)
                        .on_click(
                            cx.listener(move |this, on: &bool, _, cx| this.toggle(g, ix, *on, cx)),
                        )
                        .into_any_element()
                };
                let badge = match kind {
                    PluginType::Recommended => Some(ui::tonal_badge(
                        t("manage.mod_store.fomod.recommended"),
                        info,
                        None,
                        cx,
                    )),
                    PluginType::Required => Some(ui::neutral_badge(
                        t("manage.mod_store.fomod.required"),
                        None,
                        false,
                        cx,
                    )),
                    PluginType::NotUsable => Some(ui::tonal_badge(
                        t("manage.mod_store.fomod.not_usable"),
                        warning,
                        None,
                        cx,
                    )),
                    _ => None,
                };
                options = options.child(
                    h_flex()
                        .id(("ms-fomod-option", g * 1000 + ix))
                        .items_center()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .rounded(theme.radius)
                        .border_1()
                        .when(chosen, |r| {
                            r.bg(primary.opacity(0.12))
                                .border_color(primary.opacity(0.45))
                        })
                        .when(!chosen && focused, |r| r.bg(hover).border_color(hairline))
                        .when(!chosen && !focused, |r| {
                            r.bg(theme.secondary.opacity(0.55))
                                .border_color(hairline)
                                .hover(move |s| s.bg(hover))
                        })
                        .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                            if *hovered && this.focused != Some((g, ix)) {
                                this.focused = Some((g, ix));
                                cx.notify();
                            }
                        }))
                        .child(div().flex_1().min_w_0().child(control))
                        .children(badge),
                );
            }
            let valid = self.config().group_valid(self.step, g, &self.choices);
            col = col.child(
                v_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(div().font_semibold().text_sm().child(group.name.clone()))
                            .child(if valid {
                                ui::neutral_badge(rule, None, false, cx)
                            } else {
                                ui::tonal_badge(rule, theme.danger, None, cx)
                            }),
                    )
                    .child(options),
            );
        }
        col.into_any_element()
    }
}

impl Render for Wizard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let primary = theme.primary;
        let visible: Vec<usize> = (0..self.config().steps.len())
            .filter(|s| self.visible(*s))
            .collect();
        let position = visible.iter().position(|s| *s == self.step).unwrap_or(0);
        let last = self.next_visible(self.step + 1).is_none();
        let first = self.previous_visible().is_none();
        let step_name = self
            .config()
            .steps
            .get(self.step)
            .map(|s| s.name.clone())
            .unwrap_or_default();
        let step_badge = t_args(
            "manage.mod_store.fomod.step",
            &[
                ("step", &(position + 1).to_string()),
                ("total", &visible.len().max(1).to_string()),
            ],
        );
        let valid = self.step_valid();
        v_flex()
            .image_cache(self.images.clone())
            .gap_4()
            .child(
                h_flex()
                    .gap_2p5()
                    .items_center()
                    .child(icon_halo(IconName::Puzzle, primary, rems(1.75), cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .font_semibold()
                            .child(step_name),
                    )
                    .child(
                        ui::tonal_badge(step_badge, primary, None, cx)
                            .font_family(theme.mono_font_family.clone()),
                    ),
            )
            .child(
                h_flex()
                    .gap_4()
                    .items_start()
                    .child(
                        div()
                            .id("mod-store-fomod-groups")
                            .flex_1()
                            .min_w_0()
                            .max_h(rems(26.))
                            .overflow_y_scrollbar()
                            .child(self.render_groups(cx)),
                    )
                    .child(self.render_preview(window, cx)),
            )
            .child(
                DialogFooter::new()
                    .child(
                        Button::new("ms-fomod-back")
                            .outline()
                            .rounded_full()
                            .icon(IconName::ArrowLeft)
                            .label(t("manage.mod_store.fomod.back"))
                            .disabled(first || self.installing)
                            .on_click(cx.listener(|this, _, _, cx| this.go_back(cx))),
                    )
                    .child(if last {
                        Button::new("ms-fomod-install")
                            .primary()
                            .rounded_full()
                            .icon(IconName::Download)
                            .label(t("manage.mod_store.fomod.install"))
                            .loading(self.installing)
                            .disabled(!valid || self.installing)
                            .on_click(cx.listener(|this, _, window, cx| this.install(window, cx)))
                    } else {
                        Button::new("ms-fomod-next")
                            .primary()
                            .rounded_full()
                            .label(t("manage.mod_store.fomod.next"))
                            .icon(IconName::ArrowRight)
                            .disabled(!valid)
                            .on_click(cx.listener(|this, _, _, cx| this.go_next(cx)))
                    }),
            )
    }
}
