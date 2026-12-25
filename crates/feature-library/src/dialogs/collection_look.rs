//! Colour and icon pickers shared by [`super::collection`], [`super::smart`],
//! and [`super::categories`].

use std::ops::Range;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Selectable, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, App, AppContext as _, Context, Div, Entity, Focusable as _, Hsla,
    InteractiveElement as _, IntoElement, ParentElement as _, Rems, Render, RenderOnce,
    SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Subscription, Window,
    div, rems, transparent_black,
};
use irori_services::smart_categories::{COLOURS, format_hex_colour};
use irori_ui::categories::{QUICK_ICONS, filter_icons, is_custom_hex_colour, raw_colour_hex};
use irori_ui::components::color_wheel::hsla_to_hex6;
use irori_ui::components::{
    ColorWheel, ColorWheelPick, ColorWheelReset, ColorWheelSwatch, ColorWheelTarget,
    standard_color_wheel_labels,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::theme::UiColors;

use super::{labeled_input, muted_xs, selectable_pill, text};

/// Shared rounded tonal container card for collection and smart editors.
pub(crate) fn tonal_panel(bg_opacity: f32, cx: &App) -> Div {
    let c = UiColors::of(cx);
    v_flex()
        .w_full()
        .rounded(rems(0.75))
        .bg(c.secondary.opacity(bg_opacity))
        .border_1()
        .border_color(c.hairline)
}

/// Build the 14 theme-aware curated swatches displayed inside the Hue wheel popover.
pub(crate) fn collection_quick_swatches(cx: &App) -> Vec<ColorWheelSwatch> {
    let muted = UiColors::of(cx).muted;
    COLOURS
        .into_iter()
        .map(|c| {
            let color = irori_ui::categories::colour(Some(c), cx).unwrap_or(muted);
            ColorWheelSwatch::named(
                SharedString::from(format!("collection-wheel-swatch-{c}")),
                c,
                color,
                irori_ui::categories::colour_label(c),
            )
        })
        .collect()
}

/// Resolve an initial uppercase `RRGGBB` hex for seeding the Hue wheel.
pub(crate) fn initial_wheel_hex(colour: Option<&str>, cx: &App) -> String {
    raw_colour_hex(colour, cx).unwrap_or_else(|| hsla_to_hex6(cx.theme().primary))
}

/// Removable tonal pill with trailing `×` icon shared by collection tags and smart rule chips.
pub(crate) fn removable_pill(
    id: SharedString,
    label: SharedString,
    accent: Hsla,
    active_fg: Hsla,
    cx: &App,
) -> Stateful<Div> {
    h_flex()
        .id(id)
        .items_center()
        .gap_1()
        .px_2p5()
        .py_0p5()
        .rounded_full()
        .bg(accent.opacity(0.18))
        .border_1()
        .border_color(accent.opacity(0.6))
        .text_xs()
        .font_semibold()
        .text_color(active_fg)
        .cursor_pointer()
        .keyboard_focusable(cx)
        .child(div().max_w(rems(10.)).truncate().child(label))
        .child(Icon::new(IconName::X).xsmall().flex_shrink_0())
}

#[derive(Clone, Copy)]
enum TriggerKind {
    CustomColour(Option<Hsla>),
    MoreIcons,
}

#[derive(IntoElement)]
struct PickerTrigger {
    kind: TriggerKind,
    tooltip: SharedString,
    selected: bool,
}

impl Selectable for PickerTrigger {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }
}

fn tip_tile(id: SharedString, tip: SharedString, cx: &App) -> Stateful<Div> {
    let dbg = id.clone();
    div()
        .id(id)
        .debug_selector(move || dbg.to_string())
        .cursor_pointer()
        .keyboard_focusable(cx)
        .flex()
        .items_center()
        .justify_center()
        .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
}

impl RenderOnce for PickerTrigger {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = UiColors::of(cx);
        match self.kind {
            TriggerKind::CustomColour(custom) => {
                tip_tile("collection-colour-custom".into(), self.tooltip, cx)
                    .size(rems(1.25))
                    .rounded_full()
                    .border_2()
                    .border_color(if self.selected || custom.is_some() {
                        c.primary
                    } else {
                        c.hairline
                    })
                    .when_some(custom, |d, fill| d.bg(fill))
                    .when(custom.is_none(), |d| {
                        d.bg(c.secondary.opacity(0.45))
                            .child(Icon::new(IconName::Palette).xsmall().text_color(c.muted))
                    })
            }
            TriggerKind::MoreIcons => {
                let (idle_bg, hover_bg) = (c.secondary.opacity(0.32), c.secondary.opacity(0.75));
                tip_tile("collection-icon-more".into(), self.tooltip, cx)
                    .size(rems(1.8))
                    .rounded_full()
                    .border_1()
                    .border_color(if self.selected { c.primary } else { c.hairline })
                    .bg(if self.selected { hover_bg } else { idle_bg })
                    .text_color(if self.selected { c.fg } else { c.muted })
                    .hover(move |s| s.bg(hover_bg).text_color(c.fg))
                    .child(Icon::new(IconName::Plus).small())
            }
        }
    }
}

type IconPickCallback = Rc<dyn Fn(&'static str, &mut Window, &mut App)>;

const ICON_GROUPS: [(&str, &str, Range<usize>); 7] = [
    ("all", "library.collection.icon_group.all", 0..usize::MAX),
    ("action", "library.collection.icon_group.action", 0..9),
    ("fantasy", "library.collection.icon_group.fantasy", 9..19),
    ("strategy", "library.collection.icon_group.strategy", 19..29),
    ("media", "library.collection.icon_group.media", 29..41),
    ("cozy", "library.collection.icon_group.cozy", 41..52),
    ("awards", "library.collection.icon_group.awards", 52..64),
];

fn icon_tooltip(slug: &str) -> SharedString {
    slug.chars()
        .enumerate()
        .flat_map(|(ix, ch)| match (ix, ch) {
            (_, '-') => vec![' '],
            (0, c) => c.to_uppercase().collect(),
            (_, c) => vec![c],
        })
        .collect::<String>()
        .into()
}

fn icon_tile(
    id_prefix: &'static str,
    slug: &str,
    glyph: IconName,
    selected_tint: Option<Hsla>,
    size: Rems,
    round_full: bool,
    cx: &App,
) -> Stateful<Div> {
    let c = UiColors::of(cx);
    let (idle_bg, hover_bg) = (c.secondary.opacity(0.32), c.secondary.opacity(0.75));
    let tile = tip_tile(format!("{id_prefix}-{slug}").into(), icon_tooltip(slug), cx)
        .size(size)
        .border_1()
        .when_some(selected_tint, |el, tint| {
            let fg = legible(tint, &[c.bg], TEXT_CONTRAST, cx);
            el.bg(tint.opacity(0.2)).border_color(tint).text_color(fg)
        })
        .when(selected_tint.is_none(), |el| {
            el.bg(idle_bg)
                .border_color(c.hairline)
                .text_color(c.muted)
                .hover(move |s| s.bg(hover_bg).text_color(c.fg))
        })
        .child(Icon::new(glyph).small());
    if round_full {
        tile.rounded_full()
    } else {
        tile.rounded(cx.theme().radius)
    }
}

fn swatch_dot(
    id: SharedString,
    bg: Option<Hsla>,
    border: Hsla,
    tip: SharedString,
    cx: &App,
) -> Stateful<Div> {
    tip_tile(id, tip, cx)
        .size(rems(1.25))
        .rounded_full()
        .when_some(bg, |d, fill| d.bg(fill))
        .border_2()
        .border_color(border)
}

fn look_popover<V: 'static, E: Render + 'static>(
    id: &'static str,
    anchor: Anchor,
    open: bool,
    trigger: PickerTrigger,
    content: Entity<E>,
    on_open: impl Fn(&mut V, bool, &mut Window, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> AnyElement {
    Popover::new(id)
        .appearance(false)
        .anchor(anchor)
        .open(open)
        .trigger(trigger)
        .on_open_change(cx.listener(move |this, open: &bool, w, cx| {
            on_open(this, *open, w, cx);
            cx.notify();
        }))
        .content(move |_, _, cx| irori_ui::surface::popover_frame(content.clone(), cx))
        .into_any_element()
}

fn wheel_seed(
    colour: Option<&str>,
    cx: &App,
) -> (String, String, Vec<ColorWheelSwatch>, ColorWheelReset) {
    (
        initial_wheel_hex(colour, cx),
        initial_wheel_hex(None, cx),
        collection_quick_swatches(cx),
        ColorWheelReset::Clear {
            has_value: colour.is_some(),
        },
    )
}

/// Searchable popover displaying all 64 curated collection icons with category filters.
pub(crate) struct IconPickerPopover {
    search: Entity<InputState>,
    group: usize,
    selected_slug: String,
    tint_colour: Option<String>,
    on_pick: IconPickCallback,
    _subscriptions: Vec<Subscription>,
}

impl IconPickerPopover {
    pub(crate) fn new(
        selected_slug: Option<&str>,
        tint_colour: Option<String>,
        on_pick: impl Fn(&'static str, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = labeled_input(
            t("library.collection.icon_search_placeholder"),
            None,
            window,
            cx,
        );
        let sub = cx.subscribe_in(&search, window, |_, _, event, _, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        Self {
            search,
            group: 0,
            selected_slug: selected_slug.unwrap_or("sparkles").to_owned(),
            tint_colour,
            on_pick: Rc::new(on_pick),
            _subscriptions: vec![sub],
        }
    }

    pub(crate) fn sync(
        &mut self,
        selected_slug: Option<&str>,
        tint_colour: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.selected_slug = selected_slug.unwrap_or("sparkles").to_owned();
        self.tint_colour = tint_colour;
        cx.notify();
    }

    pub(crate) fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.group = 0;
        if !self.search.read(cx).value().is_empty() {
            self.search
                .update(cx, |s, cx| s.set_value(String::new(), window, cx));
        }
    }
}

impl Render for IconPickerPopover {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let query = text(&self.search, cx);
        let searching = !query.trim().is_empty();
        let range = ICON_GROUPS
            .get(self.group)
            .map_or(0..usize::MAX, |g| g.2.clone());
        let matches: Vec<&'static irori_ui::categories::IconEntry> = if searching {
            filter_icons(&query)
        } else {
            let cat = &irori_ui::categories::ICON_CATALOG;
            cat[range.start.min(cat.len())..range.end.min(cat.len())]
                .iter()
                .collect()
        };
        let c = UiColors::of(cx);
        let tint =
            irori_ui::categories::colour(self.tint_colour.as_deref(), cx).unwrap_or(c.primary);

        let group_chips = (!searching).then(|| {
            h_flex()
                .w_full()
                .flex_wrap()
                .gap_1()
                .children(ICON_GROUPS.iter().enumerate().map(|(ix, (id, key, _))| {
                    selectable_pill(format!("icon-group-{id}"), t(key), ix == self.group, cx)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.group = ix;
                            cx.notify();
                        }))
                }))
        });

        v_flex()
            .id("collection-icon-popover-body")
            .debug_selector(|| "collection-icon-popover-body".into())
            .w(rems(21.5))
            .gap_2()
            .child(
                Input::new(&self.search)
                    .small()
                    .cleanable(true)
                    .prefix(Icon::new(IconName::Search).xsmall()),
            )
            .children(group_chips)
            .child(if matches.is_empty() {
                div()
                    .w_full()
                    .py_4()
                    .flex()
                    .justify_center()
                    .child(muted_xs(
                        t_args("library.collection.no_icons_match", &[("query", &query)]),
                        cx,
                    ))
                    .into_any_element()
            } else {
                let grid = v_flex()
                    .id("collection-icon-popover-grid")
                    .debug_selector(|| "collection-icon-popover-grid".into())
                    .size_full()
                    .overflow_y_scrollbar()
                    .pr_3()
                    .child(h_flex().w_full().flex_wrap().gap_1p5().children(
                        matches.into_iter().map(|entry| {
                            let (slug, on_pick) = (entry.slug, self.on_pick.clone());
                            let sel = (self.selected_slug == slug).then_some(tint);
                            icon_tile(
                                "collection-more-icon",
                                slug,
                                entry.icon,
                                sel,
                                rems(1.9),
                                false,
                                cx,
                            )
                            .on_click(move |_, w, cx| on_pick(slug, w, cx))
                        }),
                    ));
                v_flex()
                    .debug_selector(|| "collection-icon-popover-viewport".into())
                    .w_full()
                    .max_h(rems(13.5))
                    .child(
                        v_flex()
                            .flex_1()
                            .w_full()
                            .overflow_hidden()
                            .child(div().flex_1().w_full().overflow_hidden().child(grid)),
                    )
                    .into_any_element()
            })
    }
}

/// Shared colour-wheel + icon-popover state owned by collection and smart editors.
pub(crate) struct LookPickerState {
    pub(crate) colour: Option<String>,
    pub(crate) color_wheel: Entity<ColorWheel>,
    pub(crate) color_popover_open: bool,
    pub(crate) icon: Option<String>,
    pub(crate) icon_popover: Entity<IconPickerPopover>,
    pub(crate) icon_popover_open: bool,
}

impl LookPickerState {
    pub(crate) fn new<V: 'static>(
        colour: Option<String>,
        icon: Option<String>,
        get: fn(&mut V) -> &mut Self,
        on_user_icon: Option<fn(&mut V)>,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Self {
        let (init_hex, fallback_hex, swatches, reset) = wheel_seed(colour.as_deref(), cx);
        let (weak_wheel, weak_icon) = (cx.entity().downgrade(), cx.entity().downgrade());
        let color_wheel = cx.new(|cx| {
            ColorWheel::new(
                ColorWheelTarget {
                    hex: &init_hex,
                    fallback_hex: &fallback_hex,
                    reset,
                    pair_hex: None,
                },
                standard_color_wheel_labels(
                    t("library.categories.colour"),
                    t("ui.category.colour.none"),
                ),
                swatches,
                irori_ui::components::color_wheel::wheel_image(),
                move |pick, _, _, cx| {
                    let _ = weak_wheel.update(cx, |this, cx| {
                        let look = get(this);
                        match pick {
                            ColorWheelPick::Hex(hex) => {
                                look.colour = format_hex_colour(&hex);
                                look.sync_icon_popover(cx);
                            }
                            ColorWheelPick::Named(name) => look.set_colour(Some(name), cx),
                            ColorWheelPick::Cleared => look.set_colour(None, cx),
                        }
                        cx.notify();
                    });
                },
                window,
                cx,
            )
        });
        let icon_popover = cx.new(|cx| {
            IconPickerPopover::new(
                icon.as_deref(),
                colour.clone(),
                move |slug, _, cx| {
                    let _ = weak_icon.update(cx, |this, cx| {
                        let look = get(this);
                        look.set_icon(slug, cx);
                        look.icon_popover_open = false;
                        if let Some(cb) = on_user_icon {
                            cb(this);
                        }
                        cx.notify();
                    });
                },
                window,
                cx,
            )
        });
        Self {
            colour,
            color_wheel,
            color_popover_open: false,
            icon,
            icon_popover,
            icon_popover_open: false,
        }
    }

    pub(crate) fn sync_icon_popover(&self, cx: &mut App) {
        let (icon, colour) = (self.icon.clone(), self.colour.clone());
        self.icon_popover
            .update(cx, |p, cx| p.sync(icon.as_deref(), colour, cx));
    }

    pub(crate) fn set_icon(&mut self, slug: &str, cx: &mut App) {
        self.icon = (slug != "sparkles").then(|| slug.to_owned());
        self.sync_icon_popover(cx);
    }

    pub(crate) fn set_colour(&mut self, colour: Option<String>, cx: &mut App) {
        self.colour = colour;
        self.color_popover_open = false;
        self.sync_icon_popover(cx);
    }

    pub(crate) fn toggle_colour_popover(&mut self, open: bool, window: &mut Window, cx: &mut App) {
        self.color_popover_open = open;
        if open {
            let (hex, fallback, swatches, reset) = wheel_seed(self.colour.as_deref(), cx);
            self.color_wheel.update(cx, |w, cx| {
                w.set_quick_swatches(swatches, cx);
                w.rebind(
                    t("library.categories.colour"),
                    ColorWheelTarget {
                        hex: &hex,
                        fallback_hex: &fallback,
                        reset,
                        pair_hex: None,
                    },
                    window,
                    cx,
                );
            });
        }
    }

    pub(crate) fn toggle_icon_popover(&mut self, open: bool, window: &mut Window, cx: &mut App) {
        self.icon_popover_open = open;
        if open {
            self.icon_popover
                .update(cx, |p, cx| p.clear_search(window, cx));
            self.sync_icon_popover(cx);
        }
    }

    pub(crate) fn render_colour<V: 'static>(
        &self,
        get: fn(&mut V) -> &mut Self,
        cx: &mut Context<V>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let colour = self.colour.as_deref();
        let custom_colour = is_custom_hex_colour(colour)
            .then(|| irori_ui::categories::colour(colour, cx))
            .flatten();
        let custom_tip = colour
            .filter(|col| is_custom_hex_colour(Some(col)))
            .map_or_else(
                || t("library.collection.custom_colour"),
                irori_ui::categories::colour_label,
            );
        h_flex()
            .w_full()
            .items_center()
            .gap_2()
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .child(
                        swatch_dot(
                            "collection-colour-none".into(),
                            None,
                            if colour.is_none() {
                                c.primary
                            } else {
                                c.border
                            },
                            t("ui.category.colour.none"),
                            cx,
                        )
                        .child(Icon::new(IconName::X).xsmall().text_color(c.muted))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            get(this).set_colour(None, cx);
                            cx.notify();
                        })),
                    )
                    .children(COLOURS.into_iter().map(|col| {
                        let swatch = irori_ui::categories::colour(Some(col), cx).unwrap_or(c.muted);
                        swatch_dot(
                            format!("collection-colour-{col}").into(),
                            Some(swatch),
                            if colour == Some(col) {
                                c.primary
                            } else {
                                transparent_black()
                            },
                            irori_ui::categories::colour_label(col),
                            cx,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            get(this).set_colour(Some(col.to_owned()), cx);
                            cx.notify();
                        }))
                    }))
                    .child(look_popover(
                        "collection-colour-wheel-popover",
                        Anchor::TopLeft,
                        self.color_popover_open,
                        PickerTrigger {
                            kind: TriggerKind::CustomColour(custom_colour),
                            tooltip: custom_tip,
                            selected: false,
                        },
                        self.color_wheel.clone(),
                        move |this, open, w, cx| get(this).toggle_colour_popover(open, w, cx),
                        cx,
                    )),
            )
            .into_any_element()
    }

    pub(crate) fn render_icon<V: 'static>(
        &self,
        get: fn(&mut V) -> &mut Self,
        on_user_icon: Option<fn(&mut V)>,
        cx: &mut Context<V>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let tint = irori_ui::categories::colour(self.colour.as_deref(), cx).unwrap_or(c.primary);
        let active_slug = self.icon.as_deref().unwrap_or("sparkles");
        let mut visible_slugs: Vec<String> =
            QUICK_ICONS.into_iter().take(8).map(str::to_owned).collect();
        if !visible_slugs.iter().any(|s| s == active_slug) {
            visible_slugs.insert(1, active_slug.to_owned());
        }
        v_flex()
            .w_full()
            .gap_1()
            .child(
                h_flex()
                    .id("collection-icon-picker")
                    .debug_selector(|| "collection-icon-picker".into())
                    .w_full()
                    .flex_wrap()
                    .gap_1()
                    .children(visible_slugs.into_iter().map(|slug| {
                        let glyph = irori_ui::categories::icon_by_name(
                            Some(slug.as_str()),
                            IconName::Sparkles,
                        );
                        let sel = (active_slug == slug).then_some(tint);
                        icon_tile("collection-icon", &slug, glyph, sel, rems(1.8), true, cx)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                get(this).set_icon(&slug, cx);
                                if let Some(cb) = on_user_icon {
                                    cb(this);
                                }
                                cx.notify();
                            }))
                    }))
                    .child(look_popover(
                        "collection-icon-popover",
                        Anchor::TopRight,
                        self.icon_popover_open,
                        PickerTrigger {
                            kind: TriggerKind::MoreIcons,
                            tooltip: t("library.collection.more_icons"),
                            selected: false,
                        },
                        self.icon_popover.clone(),
                        move |this, open, w, cx| get(this).toggle_icon_popover(open, w, cx),
                        cx,
                    )),
            )
            .into_any_element()
    }
}

/// Clean tonal capsule input (`appearance(false)`) with hairline border that
/// shifts smoothly to accent on focus without clipped rectangular rings.
pub(crate) fn capsule_input(
    state: &Entity<InputState>,
    prefix: Option<AnyElement>,
    small: bool,
    cleanable: bool,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let border = if state.focus_handle(cx).is_focused(window) {
        c.primary.opacity(0.65)
    } else {
        c.hairline
    };
    let input = Input::new(state)
        .appearance(false)
        .cleanable(cleanable)
        .when(small, |i| i.small());
    h_flex()
        .w_full()
        .h(if small { rems(1.9) } else { rems(2.35) })
        .px_3()
        .gap_2()
        .items_center()
        .rounded_full()
        .bg(c.secondary.opacity(0.5))
        .border_1()
        .border_color(border)
        .children(prefix)
        .child(div().flex_1().min_w_0().child(input))
        .into_any_element()
}

/// [`capsule_input`] with a leading muted xsmall icon.
pub(crate) fn icon_capsule(
    state: &Entity<InputState>,
    icon: IconName,
    small: bool,
    cleanable: bool,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let prefix = Icon::new(icon)
        .xsmall()
        .text_color(UiColors::of(cx).muted)
        .into_any_element();
    capsule_input(state, Some(prefix), small, cleanable, window, cx)
}

/// Keep the editable identity together and leave room for long music paths.
pub(crate) fn appearance(
    colours: AnyElement,
    icons: AnyElement,
    music: Div,
    pin: impl IntoElement,
    cx: &App,
) -> Div {
    tonal_panel(0.24, cx)
        .gap_2()
        .px_3()
        .py_2()
        .child(
            h_flex()
                .w_full()
                .items_center()
                .gap_2()
                .child(div().flex_1().min_w_0().child(colours))
                .child(
                    div()
                        .w(rems(20.5))
                        .max_w(gpui_kit::relative(0.46))
                        .child(icons),
                ),
        )
        .child(
            h_flex()
                .w_full()
                .items_center()
                .gap_3()
                .child(div().flex_1().min_w_0().child(music))
                .child(div().flex_none().child(pin)),
        )
}
