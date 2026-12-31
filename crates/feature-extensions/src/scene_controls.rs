//! Host-owned screen labels and independent profile switches. Only read the
//! panel's existing snapshot, never walk an installation folder while drawing.
use gpui_kit::Styled as _;
use gpui_kit::component::{h_flex, switch::Switch};
use gpui_kit::{AnyElement, App, ElementId, IntoElement as _, SharedString};
use gpui_kit::{InteractiveElement as _, ParentElement as _, Window, div};
use irori_packs::{InstalledPack, PackTarget, scenes, surfaces::Surface};
use irori_settings_schema::settings::{
    CoverCaption, Density, ListRowSize, PackSlotsPrefs, SceneChoice, UiPrefs,
};
use irori_ui::{i18n::t, theme_registry::screens};
use std::{collections::BTreeMap, rc::Rc, sync::Arc};

pub(crate) use irori_ui_widgets::labels::{density, label};

/// Only small validated flags leave the inventory worker. The full trees and
/// diagnostics are unnecessary for both the list and the profile editor.
#[derive(Debug, Default, Clone)]
pub(crate) struct Offers(Arc<BTreeMap<String, BTreeMap<String, Support>>>);

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Support {
    layout: bool,
    motion: bool,
    options: scenes::Options,
}

impl Offers {
    pub(crate) fn read(packs: &[InstalledPack]) -> Self {
        let mut offers = BTreeMap::new();
        for pack in packs {
            let m = &pack.manifest;
            if !m.extra.contains_key("scenes") {
                continue;
            }
            let mut screens = BTreeMap::new();
            for (id, v) in scenes::Compiled::read(m, &mut Vec::new()).0 {
                let layout = v.widgets.is_some() || v.root.is_some();
                let motion = v.motion.is_some_and(|motion| !motion.rules.is_empty());
                if layout || motion {
                    let mut options = v.options;
                    if options.cover_right.is_some()
                        && v.root
                            .as_ref()
                            .and_then(scenes::Node::cover_branch)
                            .is_none()
                    {
                        options.cover_right = None;
                    }
                    screens.insert(
                        id,
                        Support {
                            layout,
                            motion,
                            options,
                        },
                    );
                }
            }
            if !screens.is_empty() {
                offers.insert(m.id.clone(), screens);
            }
        }
        Self(Arc::new(offers))
    }
    pub(crate) fn remove(&mut self, id: &str) {
        Arc::make_mut(&mut self.0).remove(id);
    }
    pub(crate) fn support(&self, slots: &PackSlotsPrefs, id: &str) -> Support {
        use irori_packs::composition::PackSlotKind as Slot;
        let read = |slot: Slot| {
            slot.effective(slots)
                .and_then(|k| self.0.get(k))
                .and_then(|map| map.get(id))
                .copied()
                .unwrap_or_default()
        };
        if scenes::target(id) != PackTarget::Desktop {
            return read(Slot::BigPicture);
        }
        let mut support = read(Slot::Structure);
        let movement = read(Slot::Motion);
        support.motion = movement.motion;
        support.options.intensity = movement.options.intensity;
        support
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Change {
    Layout(bool),
    Motion(bool),
    Cover(Option<bool>),
    Details(Option<bool>),
    FilterLabel(Option<bool>),
    Caption(Option<CoverCaption>),
    RowSize(Option<ListRowSize>),

    Density(Option<Density>),
    Intensity(Option<u8>),
}
impl Change {
    pub(crate) fn apply_choice(self, p: &mut SceneChoice) {
        match self {
            Self::Layout(v) => p.layout = v,
            Self::Motion(v) => p.motion = v,
            Self::Cover(v) => p.cover_right = v,
            Self::Details(v) => p.details = v,
            Self::FilterLabel(v) => p.filter_label = v,
            Self::Caption(v) => p.caption = v,
            Self::RowSize(v) => p.row_size = v,

            Self::Density(v) => p.density = v,
            Self::Intensity(v) => p.intensity = v,
        }
    }
}
pub(crate) type Edit = Rc<dyn Fn(Change, &mut Window, &mut App)>;

fn toggle(surface: Surface, motion: bool, checked: bool, grouped: bool, edit: Edit) -> AnyElement {
    let key = if motion {
        "addons.scene.motion"
    } else {
        "addons.studio.flow"
    };
    let title = format!("{} · {}", label(surface), t(key));
    let selector = format!("theme-{}-{key}", surface.id);
    let switch = Switch::new(ElementId::Name(selector.clone().into()))
        .tab_stop(true)
        .checked(checked)
        .accessibility_label(title.clone())
        .label(if grouped { t(key) } else { title.into() })
        .on_click(move |&next: &bool, w, cx| {
            edit(
                if motion {
                    Change::Motion(next)
                } else {
                    Change::Layout(next)
                },
                w,
                cx,
            );
        });
    div()
        .debug_selector(move || selector.clone())
        .child(switch)
        .into_any_element()
}

pub(crate) fn append(rows: &mut Vec<AnyElement>, prefs: &UiPrefs, offers: &Offers, cx: &App) {
    let Some(registry) = screens(cx) else { return };
    for surface in registry.editable() {
        let id = surface.id;
        let support = offers.support(&prefs.pack_slots, id);
        let saved = prefs.scenes.get(id);
        if !support.show_control(saved) {
            continue;
        }
        support.rows(
            rows,
            surface,
            saved,
            false,
            Rc::new(move |change, w, cx| {
                crate::slots_prefs::change_appearance(w, cx, move |ui| {
                    ui.scenes.update(id, |v| change.apply_choice(v));
                });
            }),
        );
    }
}

impl Support {
    pub(crate) fn show_control(self, saved: Option<&SceneChoice>) -> bool {
        self.layout || self.motion || saved.is_some_and(|p| p.layout || p.motion)
    }

    pub(crate) fn rows(
        self,
        rows: &mut Vec<AnyElement>,
        surface: Surface,
        saved: Option<&SceneChoice>,
        grouped: bool,
        edit: Edit,
    ) {
        let layout = saved.is_some_and(|p| p.layout);
        let motion = saved.is_some_and(|p| p.motion);
        // A stale opt-in can still be turned off after a pack is removed.
        let layout_switch =
            (self.layout || layout).then(|| toggle(surface, false, layout, grouped, edit.clone()));
        let motion_switch =
            (self.motion || motion).then(|| toggle(surface, true, motion, grouped, edit.clone()));
        if grouped {
            rows.push(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .gap_3()
                    .children(layout_switch)
                    .children(motion_switch)
                    .into_any_element(),
            );
        } else {
            rows.extend(layout_switch);
            rows.extend(motion_switch);
        }
        if layout && self.layout {
            if let Some(default) = self.options.cover_right {
                rows.push(choices(
                    surface,
                    "addons.scene.block.library.edit.slot.cover",
                    vec![
                        (false, t("addons.label.left")),
                        (true, t("addons.label.right")),
                    ],
                    saved.and_then(|p| p.cover_right),
                    default,
                    Change::Cover,
                    &edit,
                ));
            }
            if let Some(default) = self.options.details {
                rows.push(choices(
                    surface,
                    "settings.detail_rows.group_details",
                    [true, false]
                        .into_iter()
                        .map(|v| (v, irori_ui_widgets::labels::detail_label(v)))
                        .collect(),
                    saved.and_then(|p| p.details),
                    default,
                    Change::Details,
                    &edit,
                ));
            }
            if let Some(default) = self.options.filter_label {
                rows.push(choices(
                    surface,
                    "library.toolbar.filters",
                    [true, false]
                        .into_iter()
                        .map(|v| (v, irori_ui_widgets::labels::filter_label(v)))
                        .collect(),
                    saved.and_then(|p| p.filter_label),
                    default,
                    Change::FilterLabel,
                    &edit,
                ));
            }
            if let Some(default) = self.options.caption {
                rows.push(choices(
                    surface,
                    "addons.scene.block.library.edit.slot.cover",
                    [
                        CoverCaption::Full,
                        CoverCaption::Title,
                        CoverCaption::Hover,
                        CoverCaption::None,
                    ]
                    .into_iter()
                    .map(|v| (v, irori_ui_widgets::labels::caption_label(v)))
                    .collect(),
                    saved.and_then(|p| p.caption),
                    default,
                    Change::Caption,
                    &edit,
                ));
            }
            if let Some(default) = self.options.row_size {
                rows.push(choices(
                    surface,
                    "library.look.row_size",
                    [
                        ListRowSize::Medium,
                        ListRowSize::Compact,
                        ListRowSize::Large,
                    ]
                    .into_iter()
                    .map(|v| (v, irori_ui_widgets::labels::row_label(v)))
                    .collect(),
                    saved.and_then(|p| p.row_size),
                    default,
                    Change::RowSize,
                    &edit,
                ));
            }
            if let Some(default) = self.options.density {
                rows.push(choices(
                    surface,
                    "addons.studio.density",
                    [Density::Compact, Density::Comfortable, Density::Spacious]
                        .into_iter()
                        .map(|d| (d, density(d)))
                        .collect(),
                    saved.and_then(|p| p.density),
                    default,
                    Change::Density,
                    &edit,
                ));
            }
        }
        if motion
            && self.motion
            && let Some(default) = self.options.intensity
        {
            let current = saved.and_then(|p| p.intensity);
            let mut values = vec![0u8, 25, 50, 75, 100];
            values.extend(current);
            values.push(default);
            values.sort_unstable();
            values.dedup();
            rows.push(choices(
                surface,
                "addons.scene.block.library.look.bg_strength",
                values
                    .into_iter()
                    .map(|n| (n, format!("{n}%").into()))
                    .collect(),
                current,
                default,
                Change::Intensity,
                &edit,
            ));
        }
    }
}

fn choices<T: Copy + PartialEq + 'static>(
    surface: Surface,
    key: &'static str,
    values: Vec<(T, SharedString)>,
    current: Option<T>,
    default: T,
    change: fn(Option<T>) -> Change,
    edit: &Edit,
) -> AnyElement {
    use irori_ui::components::{CapsuleBtn, CapsuleBtnExt as _, CapsuleBtnVariant};
    let mut row = h_flex()
        .gap_1()
        .flex_wrap()
        .w_full()
        .child(div().text_sm().child(t(key)));
    let fallback = t("settings.addons.slots.default_option");
    let name = values
        .iter()
        .find(|(v, _)| *v == default)
        .map(|(_, text)| format!("{fallback} · {text}").into())
        .unwrap_or(fallback);
    let all =
        std::iter::once((None, name)).chain(values.into_iter().map(|(v, label)| (Some(v), label)));
    for (i, (v, name)) in all.enumerate() {
        let id = surface.id;
        let selected = current == v;
        let selector = format!("scene-{id}-{key}-{i}");
        let mut b = CapsuleBtn::new(
            ElementId::Name(selector.clone().into()),
            if selected {
                CapsuleBtnVariant::Primary
            } else {
                CapsuleBtnVariant::Outline
            },
        );
        b.label = Some(name.clone());
        b.toggled = Some(selected);
        let edit = edit.clone();
        row = row.child(
            b.md()
                .debug(selector)
                .tip_a11y(format!("{} · {} · {name}", label(surface), t(key)).into())
                .on_press(move |_, w, cx| edit(change(v), w, cx)),
        );
    }
    row.into_any_element()
}
