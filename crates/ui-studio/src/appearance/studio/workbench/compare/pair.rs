//! One GPUI rendering boundary per comparison. Editing a project, changing
//! screens or leaving Compare drops the entity and both prepared scenes.
use super::*;
use gpui_kit::{Hsla, Pixels, Point, ScrollHandle, Size, WeakEntity};
use std::cell::Cell;

#[derive(PartialEq)]
struct Metrics {
    visible: Size<Pixels>,
    rem: Pixels,
    scale: f32,
    base: Option<Pixels>,
    font: SharedString,
    language: String,
    foreground: Hsla,
    accent: Hsla,
    offsets: [Point<Pixels>; 2],
}

impl Metrics {
    fn read(scrolls: &[ScrollHandle; 2], window: &Window, cx: &App) -> Self {
        Self {
            visible: crate::host::style::visible_size(window),
            rem: window.rem_size(),
            scale: window.scale_factor(),
            base: crate::host::theme::unzoomed_font_size(cx),
            font: window.text_style().font_family.clone(),
            language: crate::host::i18n::language(),
            foreground: cx.theme().muted_foreground,
            accent: cx.theme().primary,
            offsets: scrolls.each_ref().map(ScrollHandle::offset),
        }
    }
}

pub(super) struct Pair {
    owner: WeakEntity<Sheet>,
    surface: Surface,
    sides: [Side; 2],
    metrics: Option<Metrics>,
    _preferences: Option<gpui_kit::Subscription>,
    height: Rc<Cell<Option<Pixels>>>,
    #[cfg(test)]
    renders: usize,
}

impl Pair {
    pub(super) fn new(
        owner: WeakEntity<Sheet>,
        surface: Surface,
        sides: [Side; 2],
        cx: &mut Context<Self>,
    ) -> Self {
        // Card measurements can change with the active display preferences.
        // The subscription lives only as long as this comparison.
        let settings = cx
            .try_global::<crate::host::Models>()
            .map(|m| m.settings.clone());
        let preferences = settings.map(|settings| {
            cx.observe(&settings, |this, _, cx| {
                this.height.set(None);
                cx.notify();
            })
        });
        Self {
            owner,
            surface,
            sides,
            metrics: None,
            _preferences: preferences,
            height: Default::default(),
            #[cfg(test)]
            renders: 0,
        }
    }

    pub(super) fn element(
        entity: &Entity<Self>,
        scrolls: &[ScrollHandle; 2],
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let pair = entity.read(cx);
        let height = pair
            .height
            .get()
            .filter(|_| pair.metrics.as_ref() == Some(&Metrics::read(scrolls, window, cx)));
        super::super::super::measured_view(entity.clone(), height, window)
    }
}

impl Render for Pair {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(owner) = self.owner.upgrade() else {
            return div().into_any_element();
        };
        let sheet = owner.read(cx);
        let Some(state) = &sheet.studio else {
            return div().into_any_element();
        };
        let Some(c) = &state.comparison else {
            return div().into_any_element();
        };
        #[cfg(test)]
        {
            self.renders += 1;
        }
        self.metrics = Some(Metrics::read(&c.scrolls, w, cx));
        let measured = self.height.clone();
        let row = sheet.layout_pair(state, self.surface, &self.sides, &c.scrolls, w, cx);
        v_flex()
            .w_full()
            .min_w_0()
            .on_children_prepainted(move |items, _, _| {
                measured.set(items.first().map(|b| b.size.height))
            })
            .child(row)
            .into_any_element()
    }
}

#[cfg(test)]
impl Comparison {
    pub(in super::super) fn sample_state(&self, cx: &App) -> (usize, impl Fn() -> bool + use<>) {
        let pair = self.pair.as_ref().unwrap();
        let weak = pair.downgrade();
        (pair.read(cx).renders, move || weak.upgrade().is_some())
    }
}
