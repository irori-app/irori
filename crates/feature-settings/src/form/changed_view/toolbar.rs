//! Local inspector state. Never restore over changes made since a reset.
use super::*;
use crate::form::{FormTarget, control_helpers::reset_icon_btn};
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::{AppContext as _, Entity, Focusable as _};

#[derive(Default)]
pub(crate) struct Inspector {
    pub(super) section: Option<ChangedBucket>,
    pub(super) search: Option<Entity<InputState>>,
    rollback: Vec<Reset>,
}
struct Reset {
    key: &'static str,
    before: Value,
    after: Option<Value>,
}

impl SettingsForm {
    pub(crate) fn has_undo(&self, cx: &gpui_kit::App) -> bool {
        let FormTarget::Game(id) = &self.target else {
            return false;
        };
        if self.inspector.rollback.is_empty() {
            return false;
        }
        let values = backend(cx).settings.overrides(id);
        self.inspector
            .rollback
            .iter()
            .all(|r| values.0.get(r.key) == r.after.as_ref())
    }
    pub(super) fn reset_inspected(
        &mut self,
        paths: &[&'static str],
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let FormTarget::Game(id) = self.target.clone() else {
            return;
        };
        let store = backend(cx);
        let before = store.settings.overrides(&id);
        for &path in paths {
            self.reset_field(path, w, cx);
        }
        let after = store.settings.overrides(&id);
        self.inspector.rollback = paths
            .iter()
            .map(|p| crate::value::override_key(p))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .filter_map(|key| {
                let original = before.0.get(key)?;
                let current = after.0.get(key);
                (Some(original) != current).then(|| Reset {
                    key,
                    before: original.clone(),
                    after: current.cloned(),
                })
            })
            .collect();
        self.reset_selection.clear();
        self.inspector.search = None;
        self.inspector.section = None;
        cx.notify();
    }
    fn undo_reset(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.has_undo(cx) {
            return;
        }
        if let FormTarget::Game(id) = &self.target {
            for r in self.inspector.rollback.drain(..) {
                backend(cx)
                    .settings
                    .set_game_value(id, r.key, Some(r.before));
            }
            self.reload(w, cx);
        }
    }
    pub(super) fn row_actions(&self, spec: &'static FieldSpec, cx: &Context<Self>) -> AnyElement {
        let path = spec.path;
        let reset = reset_icon_btn(
            ElementId::Name(format!("reset-{path}").into()),
            Some(format!("reset-{path}").into()),
            Box::new(cx.listener(move |this, _, w, cx| this.reset_inspected(&[path], w, cx))),
        );
        let edit =
            (!matches!(spec.kind, FieldKind::Custom(CustomKind::PrefixProfile))).then(|| {
                let mut btn = capsule_btn(
                    ElementId::Name(format!("changed-edit-{path}").into()),
                    CapsuleBtnVariant::Ghost,
                    Size::XSmall,
                    Some(IconName::Pencil),
                    None,
                    Box::new(
                        cx.listener(move |_, _, _, cx| cx.emit(crate::form::JumpToField(spec))),
                    ),
                );
                btn.tooltip = Some(t("settings.common.edit"));
                btn.debug_id = Some(format!("changed-edit-{path}").into());
                btn
            });
        h_flex()
            .gap_1()
            .children(edit)
            .child(reset)
            .into_any_element()
    }
    fn start_selection(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let input =
            cx.new(|cx| InputState::new(w, cx).placeholder(t("settings.common.search_settings")));
        cx.observe(&input, |_, _, cx| cx.notify()).detach();
        input.read(cx).focus_handle(cx).focus(w, cx);
        self.inspector.search = Some(input);
        cx.notify();
    }
    pub(super) fn inspector_bar(
        &self,
        groups: Vec<ChangedBucket>,
        visible: Vec<&'static str>,
        selected: Vec<&'static str>,
        cx: &Context<Self>,
    ) -> Div {
        let current = self.inspector.section.filter(|g| groups.contains(g));
        let label =
            current.map_or_else(|| t("settings.common.all"), |g| super::bucket_meta(g, cx).1);
        let choices = std::iter::once((None, t("settings.common.all")))
            .chain(
                groups
                    .into_iter()
                    .map(|g| (Some(g), super::bucket_meta(g, cx).1)),
            )
            .collect::<Vec<_>>();
        let form = cx.entity().downgrade();
        let section = Button::new("changed-section")
            .outline()
            .small()
            .rounded(crate::widgets::CAPSULE_RADIUS)
            .dropdown_caret(true)
            .label(label)
            .dropdown_menu(move |mut menu, _, _| {
                for (key, name) in choices.iter().cloned() {
                    let form = form.clone();
                    menu = menu.item(PopupMenuItem::new(name).checked(current == key).on_click(
                        move |_, _, cx| {
                            if let Some(form) = form.upgrade() {
                                form.update(cx, |f, cx| {
                                    f.inspector.section = key;
                                    f.reset_selection.clear();
                                    cx.notify()
                                });
                            }
                        },
                    ));
                }
                menu
            });
        let mut bar = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(section);
        if let Some(input) = &self.inspector.search {
            bar = bar.child(
                div()
                    .flex_1()
                    .min_w(rems(10.))
                    .child(Input::new(input).small()),
            );
            if !visible.is_empty() {
                let mut all = capsule_btn(
                    "changed-select-visible",
                    CapsuleBtnVariant::Outline,
                    Size::Small,
                    None,
                    Some(format!("{} ({})", t("settings.backup.select_all"), visible.len()).into()),
                    Box::new(cx.listener(move |this, _, _, cx| {
                        this.reset_selection = visible.iter().copied().collect();
                        cx.notify();
                    })),
                );
                all.debug_id = Some("changed-select-visible".into());
                bar = bar.child(all);
            }
            if !selected.is_empty() {
                let mut reset = capsule_btn(
                    "reset-selected",
                    CapsuleBtnVariant::Outline,
                    Size::Small,
                    Some(IconName::RotateCcw),
                    Some(
                        format!("{} ({})", t("settings.game.reset_selected"), selected.len())
                            .into(),
                    ),
                    Box::new(
                        cx.listener(move |this, _, w, cx| this.reset_inspected(&selected, w, cx)),
                    ),
                );
                reset.debug_id = Some("reset-selected".into());
                bar = bar.child(reset);
            }
            bar = bar.child(capsule_btn(
                "reset-select-cancel",
                CapsuleBtnVariant::Ghost,
                Size::Small,
                None,
                Some(t("settings.common.cancel")),
                Box::new(cx.listener(|this, _, _, cx| {
                    this.inspector.search = None;
                    this.reset_selection.clear();
                    cx.notify()
                })),
            ));
        } else {
            bar = bar.child(div().flex_1());
            if self.has_undo(cx) {
                let mut undo = capsule_btn(
                    "changed-undo",
                    CapsuleBtnVariant::Outline,
                    Size::Small,
                    Some(IconName::RotateCcw),
                    Some(t("settings.art_backlog.undo")),
                    Box::new(cx.listener(|this, _, w, cx| this.undo_reset(w, cx))),
                );
                undo.debug_id = Some("changed-undo".into());
                bar = bar.child(undo);
            }
            if choices_available(self) {
                let mut start = capsule_btn(
                    "changed-select",
                    CapsuleBtnVariant::Outline,
                    Size::Small,
                    None,
                    Some(t("settings.compat.select")),
                    Box::new(cx.listener(|this, _, w, cx| this.start_selection(w, cx))),
                );
                start.debug_id = Some("changed-select".into());
                bar = bar.child(start);
            }
        }
        bar
    }
}
fn choices_available(form: &SettingsForm) -> bool {
    form.visible_count() > 0
}
