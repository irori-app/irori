//! Non-generic interactive FOMOD installer wizard shared by the Mod Store,
//! Game Settings quick-mods panel, and the Game Page mods tab.

use std::any::Any;
use std::cell::Cell;
use std::rc::Rc;

use irori_services_mods::ModsServiceExt as _;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::radio::Radio;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, InteractiveElement as _,
    IntoElement, ObjectFit, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Subscription, Window, div,
    rems,
};
use irori_services_mods::FomodPrompt;
use irori_services_mods::mod_fomod::{Choices, GroupKind, ModuleConfig, PluginType};
use irori_ui::art::{LruImageCache, try_art_store};
use irori_ui::components::{
    CAPSULE_RADIUS, Pill, PillTone, art_img_path, clamped_modal_width, physical_width, pill_div,
};
use irori_ui::hooks::{FomodCallbacks, FomodClosedFn, FomodLabels};
use irori_ui::style::max_h_scroll;
use irori_ui::surface::{hairline_color, hover_wash, icon_halo, surface_inset};
use irori_ui::{backend, run};

/// Type-erased entrypoint wired into [`irori_ui::hooks::Hooks::open_fomod_dialog`].
pub fn open_fomod_dialog_any(
    id_prefix: &'static str,
    prompt: Box<dyn Any + Send>,
    labels: FomodLabels,
    callbacks: FomodCallbacks,
    window: &mut Window,
    cx: &mut App,
) {
    match prompt.downcast::<FomodPrompt>() {
        Ok(prompt) => open_fomod_dialog(id_prefix, *prompt, labels, callbacks, window, cx),
        Err(_) => tracing::warn!("open_fomod_dialog_any received unexpected prompt type"),
    }
}

/// Open the multi-step FOMOD installer wizard in a responsive centered dialog.
pub fn open_fomod_dialog(
    id_prefix: &'static str,
    prompt: FomodPrompt,
    labels: FomodLabels,
    mut callbacks: FomodCallbacks,
    window: &mut Window,
    cx: &mut App,
) {
    let token = prompt.token;
    let title: SharedString = prompt.mod_name.clone().into();
    let width = clamped_modal_width(50.0, window);
    let closed_once = Rc::new(Cell::new(false));
    let fire_closed: Option<FomodClosedFn> = callbacks.on_closed.take().map(|cb| {
        let guard = closed_once.clone();
        Rc::new(move |window: &mut Window, cx: &mut App| {
            if !guard.replace(true) {
                let cb = cb.clone();
                window.defer(cx, move |w, cx| cb(w, cx));
            }
        }) as FomodClosedFn
    });
    let on_dialog_close = fire_closed.clone();
    callbacks.on_closed = fire_closed;
    let wizard = cx.new(|cx| FomodWizard::new(id_prefix, prompt, labels, callbacks, cx));
    irori_ui::components::open_dialog(window, cx, move |dialog, _, _| {
        let on_dialog_close = on_dialog_close.clone();
        dialog
            .title(title.clone())
            .w(width)
            .on_close(move |_, window, cx| {
                backend(cx).cancel_fomod(token);
                if let Some(cb) = &on_dialog_close {
                    cb(window, cx);
                }
            })
            .child(wizard.clone())
    });
}

struct FomodWizard {
    id_prefix: &'static str,
    prompt: FomodPrompt,
    labels: FomodLabels,
    callbacks: FomodCallbacks,
    choices: Choices,
    step: usize,
    seen: Vec<bool>,
    focused: Option<(usize, usize)>,
    installing: bool,
    images: Entity<LruImageCache>,
    _art: Option<Subscription>,
}

impl FomodWizard {
    fn new(
        id_prefix: &'static str,
        prompt: FomodPrompt,
        labels: FomodLabels,
        callbacks: FomodCallbacks,
        cx: &mut Context<Self>,
    ) -> Self {
        let choices = prompt.config.default_choices(&|f| prompt.file_state(f));
        let steps = prompt.config.steps.len();
        let _art = try_art_store(cx).map(|store| cx.observe(&store, |_, _, cx| cx.notify()));
        let mut this = Self {
            id_prefix,
            prompt,
            labels,
            callbacks,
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
        p.config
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
        let picks = self
            .prompt
            .config
            .default_step(step, &self.choices, &|f| self.prompt.file_state(f));
        if let Some(slot) = self.choices.0.get_mut(step) {
            *slot = picks;
        }
        if let Some(flag) = self.seen.get_mut(step) {
            *flag = true;
        }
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
            if !self.seen.get(step).copied().unwrap_or(true) && self.visible(step) {
                let saved = self.step;
                self.step = step;
                self.visit();
                self.step = saved;
            }
        }
        self.installing = true;
        cx.notify();
        let b = backend(cx);
        let (token, choices) = (self.prompt.token, self.choices.clone());
        let on_installed = self.callbacks.on_installed.clone();
        let on_error = self.callbacks.on_error.clone();
        let on_closed = self.callbacks.on_closed.clone();
        let task = run(cx, async move { b.finish_fomod(token, choices).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.installing = false;
                match result {
                    Ok(name) => {
                        on_installed(name, window, cx);
                        window.close_dialog(cx);
                        if let Some(cb) = &on_closed {
                            cb(window, cx);
                        }
                    }
                    Err(e) => on_error(e, window, cx),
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
        let desc_scroll_id = ElementId::Name(format!("{}-description", self.id_prefix).into());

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
                                    .object_fit(ObjectFit::Cover)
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
                        let desc_text: SharedString = if p.description.is_empty() {
                            self.labels.no_description.clone()
                        } else {
                            p.description.clone().into()
                        };
                        col.child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .text_color(theme.foreground)
                                .child(p.name.clone()),
                        )
                        .child(max_h_scroll(
                            desc_scroll_id,
                            rems(11.5),
                            div()
                                .w_full()
                                .text_xs()
                                .line_height(rems(1.3))
                                .text_color(theme.muted_foreground)
                                .child(desc_text),
                        ))
                    }),
            )
            .into_any_element()
    }

    fn render_groups(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let hairline = hairline_color(cx);
        let hover = hover_wash(cx);
        let primary = theme.primary;
        let secondary = theme.secondary;
        let radius = theme.radius;
        let prompt = &self.prompt;
        let flags = prompt
            .config
            .flags_before(self.step, &self.choices, &|f| prompt.file_state(f));
        let Some(step) = prompt.config.steps.get(self.step) else {
            return div().into_any_element();
        };
        let prefix = self.id_prefix;
        let mut col = v_flex().gap_4();
        for (g, group) in step.groups.iter().enumerate() {
            let rule = match group.kind {
                GroupKind::ExactlyOne => self.labels.pick_one.clone(),
                GroupKind::AtMostOne => self.labels.pick_one_or_none.clone(),
                GroupKind::AtLeastOne => self.labels.pick_some.clone(),
                GroupKind::All => self.labels.all.clone(),
                GroupKind::Any => self.labels.pick_any.clone(),
            };
            let mut options = v_flex().gap_1p5();
            for (ix, plugin) in group.plugins.iter().enumerate() {
                let kind = ModuleConfig::plugin_type(plugin, &flags, &|f| prompt.file_state(f));
                let chosen = self.choices.is_chosen(self.step, g, ix);
                let focused = self.focused == Some((g, ix));
                let locked = group.kind == GroupKind::All
                    || kind == PluginType::Required
                    || kind == PluginType::NotUsable;
                let label: SharedString = plugin.name.clone().into();
                let id = ElementId::Name(format!("{prefix}-{}-{g}-{ix}", self.step).into());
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
                    PluginType::Recommended => {
                        Some(Pill::tonal(self.labels.recommended.clone(), PillTone::Info))
                    }
                    PluginType::Required => Some(Pill::neutral(self.labels.required.clone())),
                    PluginType::NotUsable => Some(Pill::tonal(
                        self.labels.not_usable.clone(),
                        PillTone::Warning,
                    )),
                    _ => None,
                };
                let option_id = ElementId::Name(format!("{prefix}-option-{g}-{ix}").into());
                options = options.child(
                    h_flex()
                        .id(option_id)
                        .items_center()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .rounded(radius)
                        .border_1()
                        .when(chosen, |r| {
                            r.bg(primary.opacity(0.12))
                                .border_color(primary.opacity(0.45))
                        })
                        .when(!chosen && focused, |r| r.bg(hover).border_color(hairline))
                        .when(!chosen && !focused, |r| {
                            r.bg(secondary.opacity(0.55))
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
                                Pill::neutral(rule)
                            } else {
                                Pill::tonal(rule, PillTone::Danger)
                            }),
                    )
                    .child(options),
            );
        }
        col.into_any_element()
    }
}

impl Render for FomodWizard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let primary = cx.theme().primary;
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
        let step_badge = (self.labels.step_badge)(position + 1, visible.len().max(1));
        let valid = self.step_valid();
        let prefix = self.id_prefix;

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
                    .child(pill_div(step_badge, PillTone::Primary, None, true, cx)),
            )
            .child(
                h_flex()
                    .gap_4()
                    .items_start()
                    .child(
                        max_h_scroll(
                            ElementId::Name(format!("{prefix}-groups").into()),
                            rems(26.),
                            div().w_full().child(self.render_groups(cx)),
                        )
                        .flex_1()
                        .min_w_0(),
                    )
                    .child(self.render_preview(window, cx)),
            )
            .child(
                DialogFooter::new()
                    .child(
                        Button::new(ElementId::Name(format!("{prefix}-back").into()))
                            .outline()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::ArrowLeft)
                            .label(self.labels.back.clone())
                            .disabled(first || self.installing)
                            .on_click(cx.listener(|this, _, _, cx| this.go_back(cx))),
                    )
                    .child(if last {
                        Button::new(ElementId::Name(format!("{prefix}-install").into()))
                            .primary()
                            .rounded(CAPSULE_RADIUS)
                            .icon(IconName::Download)
                            .label(self.labels.install.clone())
                            .loading(self.installing)
                            .disabled(!valid || self.installing)
                            .on_click(cx.listener(|this, _, window, cx| this.install(window, cx)))
                    } else {
                        Button::new(ElementId::Name(format!("{prefix}-next").into()))
                            .primary()
                            .rounded(CAPSULE_RADIUS)
                            .label(self.labels.next.clone())
                            .icon(IconName::ArrowRight)
                            .disabled(!valid)
                            .on_click(cx.listener(|this, _, _, cx| this.go_next(cx)))
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};
    use std::path::PathBuf;
    use std::sync::Arc;

    use std::rc::Rc;

    use gpui_kit::{
        AppContext as _, Bounds, TestAppContext, VisualTestContext, WindowBounds, WindowOptions,
        px, size,
    };
    use irori_services_mods::mod_fomod::{Condition, Group, Plugin, PluginKind, Step};

    use super::*;

    fn test_labels() -> FomodLabels {
        FomodLabels {
            back: SharedString::new_static("Back"),
            next: SharedString::new_static("Next"),
            install: SharedString::new_static("Install"),
            no_description: SharedString::new_static("No description"),
            pick_one: SharedString::new_static("Pick one"),
            pick_one_or_none: SharedString::new_static("Pick one or none"),
            pick_some: SharedString::new_static("Pick some"),
            all: SharedString::new_static("All"),
            pick_any: SharedString::new_static("Pick any"),
            recommended: SharedString::new_static("Recommended"),
            required: SharedString::new_static("Required"),
            not_usable: SharedString::new_static("Not usable"),
            step_badge: Rc::new(|step, total| format!("{step} / {total}").into()),
        }
    }

    fn test_callbacks() -> FomodCallbacks {
        FomodCallbacks {
            on_installed: Rc::new(|_, _, _| {}),
            on_error: Rc::new(|_, _, _| {}),
            on_closed: None,
        }
    }

    fn sample_prompt() -> FomodPrompt {
        let config = ModuleConfig {
            name: "Sample FOMOD".into(),
            image: None,
            required: Vec::new(),
            steps: vec![
                Step {
                    name: "Textures".into(),
                    visible: Condition::Always,
                    groups: vec![Group {
                        name: "Resolution".into(),
                        kind: GroupKind::ExactlyOne,
                        plugins: vec![
                            Plugin {
                                name: "2K".into(),
                                description: "Balanced".into(),
                                image: None,
                                files: Vec::new(),
                                flags: vec![("res".into(), "2k".into())],
                                kind: PluginKind::Fixed(PluginType::Recommended),
                            },
                            Plugin {
                                name: "4K".into(),
                                description: "Ultra".into(),
                                image: None,
                                files: Vec::new(),
                                flags: vec![("res".into(), "4k".into())],
                                kind: PluginKind::Fixed(PluginType::Optional),
                            },
                        ],
                    }],
                },
                Step {
                    name: "4K Extras".into(),
                    visible: Condition::Flag {
                        name: "res".into(),
                        value: "4k".into(),
                    },
                    groups: vec![Group {
                        name: "Patches".into(),
                        kind: GroupKind::AtLeastOne,
                        plugins: vec![Plugin {
                            name: "Parallax".into(),
                            description: String::new(),
                            image: None,
                            files: Vec::new(),
                            flags: Vec::new(),
                            kind: PluginKind::Fixed(PluginType::Optional),
                        }],
                    }],
                },
            ],
            conditional: Vec::new(),
        };
        FomodPrompt {
            token: 1,
            mod_name: "Sample FOMOD".into(),
            config: Arc::new(config),
            root: PathBuf::new(),
            images: Arc::new(HashMap::new()),
            present: Arc::new(HashSet::new()),
        }
    }

    #[gpui_kit::test]
    fn fomod_wizard_tracks_conditional_steps_and_selection_rules(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let options = cx.update(|cx| WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(900.), px(700.)),
                cx,
            ))),
            ..Default::default()
        });
        let (handle, wizard) = cx.update(|cx| {
            gpui_kit::open_window(options, cx, |_, cx| {
                cx.new(|cx| {
                    FomodWizard::new(
                        "test-fomod",
                        sample_prompt(),
                        test_labels(),
                        test_callbacks(),
                        cx,
                    )
                })
            })
            .expect("open fomod test window")
        });

        // Initially 2K (Recommended) is selected, so step 1 ("4K Extras") is hidden.
        cx.read_entity(&wizard, |w, _| {
            assert_eq!(w.step, 0);
            assert!(w.step_valid());
            assert!(w.choices.is_chosen(0, 0, 0));
            assert!(!w.choices.is_chosen(0, 0, 1));
            assert_eq!(w.next_visible(1), None);
        });

        // Selecting 4K unlocks step 1 and invalidates future seen flags.
        cx.update_entity(&wizard, |w, cx| {
            w.toggle(0, 1, true, cx);
            assert!(w.choices.is_chosen(0, 0, 1));
            assert!(!w.choices.is_chosen(0, 0, 0));
            assert_eq!(w.next_visible(1), Some(1));
            w.go_next(cx);
            assert_eq!(w.step, 1);
            // AtLeastOne picks the first usable option by default; unchecking it invalidates the step.
            assert!(w.step_valid());
            w.toggle(0, 0, false, cx);
            assert!(!w.step_valid());
            w.toggle(0, 0, true, cx);
            assert!(w.step_valid());
            w.go_back(cx);
            assert_eq!(w.step, 0);
        });

        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        vcx.run_until_parked();
    }

    #[gpui_kit::test]
    fn fomod_dialog_on_closed_fires_once_when_dismissed(cx: &mut TestAppContext) {
        static TEST_ROOT: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
        let root = TEST_ROOT.get_or_init(|| tempfile::tempdir().expect("temp dir"));
        let _ = irori_core::Paths::init(irori_core::Paths::under(root.path()));
        cx.executor().allow_parking();
        cx.update(gpui_kit::init);
        let backend =
            irori_services::Backend::start_for_tests(|_, _| Vec::new()).expect("backend starts");
        cx.update(|cx| irori_ui::init(backend, cx));
        let options = cx.update(|cx| WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(900.), px(700.)),
                cx,
            ))),
            ..Default::default()
        });
        struct RootHost;
        impl Render for RootHost {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().size_full()
            }
        }
        let (handle, _) = cx.update(|cx| {
            gpui_kit::open_window(options, cx, |window, cx| {
                let host = cx.new(|_| RootHost);
                cx.new(|cx| gpui_kit::component::Root::new(host, window, cx))
            })
            .expect("open fomod dialog test window")
        });
        let closed_count = Rc::new(Cell::new(0usize));
        let count_cb = closed_count.clone();
        let mut callbacks = test_callbacks();
        callbacks.on_closed = Some(Rc::new(move |_, _| {
            count_cb.set(count_cb.get() + 1);
        }));
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.update(|window, cx| {
            open_fomod_dialog(
                "test-close-fomod",
                sample_prompt(),
                test_labels(),
                callbacks,
                window,
                cx,
            );
            window.refresh();
            let _ = window.draw(cx);
            assert!(window.has_active_dialog(cx));
        });
        vcx.simulate_keystrokes("escape");
        vcx.update(|window, cx| {
            window.refresh();
            let _ = window.draw(cx);
            assert!(!window.has_active_dialog(cx));
        });
        vcx.run_until_parked();
        assert_eq!(closed_count.get(), 1);
    }
}
