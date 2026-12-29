//! A scaled structural preview. The host still owns all game actions.
//! Width probes and selection are ephemeral. Only edits enter history.
use super::*;
use gpui_kit::{Div, relative};
use irori_packs::regions::{Align, Page as GamePage};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Preset {
    Cinema,
    Compact,
    Showcase,
}

impl Preset {
    pub(super) fn matches(self, d: &Draft) -> bool {
        use std::sync::OnceLock;
        type Saved = OnceLock<Option<GamePage>>;
        static TEMPLATES: [Saved; 3] = [const { OnceLock::new() }; 3];
        TEMPLATES[self as usize]
            .get_or_init(|| self.build().ok())
            .as_ref()
            .is_some_and(|p| d.desktop.game_page == Some(*p))
    }
    pub(super) fn build(self) -> Result<GamePage> {
        let (mut page, _) = example_regions(self == Self::Compact)?;
        if self == Self::Showcase {
            page.header = Header::Compact;
            page.banner = true;
            page.align = Align::End;
            page.inspector_percent = 40;
            page.stack_below_rem = 82;
            page.regions.sort_by_key(|r| match r.block {
                Block::Information => 0,
                Block::Achievements => 1,
                Block::Media => 2,
                Block::Extensions => 3,
            });
            page.validate()?;
        }
        Ok(page)
    }
}

#[derive(Clone, Copy)]
pub(super) enum Field {
    Header,
    Banner,
    Align,
    Column,
    Stack,
}

fn next<T: Copy + PartialEq>(values: [T; 3], current: T, forward: bool) -> T {
    let i = values.iter().position(|v| *v == current).unwrap_or(0);
    values[(i + if forward { 1 } else { 2 }) % 3]
}

impl Field {
    pub(super) fn apply(self, d: &mut Draft, forward: bool) {
        let amount = if forward { 1 } else { -1 };
        let Some(p) = &mut d.desktop.game_page else {
            return;
        };
        match self {
            Self::Header => {
                p.header = if p.header == Header::Cinema {
                    Header::Compact
                } else {
                    Header::Cinema
                }
            }
            Self::Banner => p.banner = !p.banner,
            Self::Align => {
                p.align = next([Align::Start, Align::Center, Align::End], p.align, forward)
            }
            Self::Column => {
                p.inspector_percent = p
                    .inspector_percent
                    .saturating_add_signed(amount)
                    .clamp(25, 40)
            }
            Self::Stack => {
                p.stack_below_rem = p
                    .stack_below_rem
                    .saturating_add_signed(amount)
                    .clamp(62, 95)
            }
        }
    }
}

fn mark(label: SharedString, selected: bool, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .min_w_0()
        .px_2()
        .rounded_md()
        .border_1()
        .text_sm()
        .truncate()
        .border_color(if selected {
            theme.primary
        } else {
            theme.border
        })
        .bg(if selected {
            theme.primary
        } else {
            theme.secondary
        })
        .text_color(if selected {
            theme.primary_foreground
        } else {
            theme.foreground
        })
        .child(label)
}

impl Sheet {
    fn preview_widths(&self, s: &State, cx: &Context<Self>) -> Div {
        let mut widths = h_flex().gap_1().flex_wrap();
        for (id, label, width) in [
            ("mock-deck", "960 × 600", 960),
            ("mock-desk", "1280 × 800", 1280),
            ("mock-wide", "1920 × 1080", 1920),
        ] {
            let owner = cx.entity();
            widths = widths.child(
                button(id, label.into(), width == s.width)
                    .off(self.busy)
                    .on_press(move |_, w, cx| {
                        owner.update(cx, |ed, cx| {
                            if let Some(s) = &mut ed.studio {
                                s.width = width;
                                s.work.preset_width = None;
                                s.focus.focus(w, cx);
                                cx.notify();
                            }
                        })
                    }),
            );
        }
        widths
    }

    fn preview_blocks(&self, s: &State, cx: &Context<Self>) -> Div {
        let d = &self.session.current().draft;
        let mut blocks = v_flex().gap_1().min_w_0().flex_1();
        for (i, (key, hidden, _)) in rows(d).into_iter().enumerate() {
            if hidden {
                continue;
            }
            let owner = cx.entity();
            let row = h_flex()
                .id(("map", i))
                .debug_selector(move || format!("studio-map-{i}"))
                .w_full()
                .gap_1()
                .cursor_pointer()
                .child(mark(t(key), s.region == i, cx).flex_1())
                .on_click(move |_, w, cx| {
                    owner.update(cx, |ed, cx| {
                        if let Some(s) = &mut ed.studio {
                            s.region = i;
                            s.focus.focus(w, cx);
                            cx.notify();
                        }
                    })
                });
            blocks = blocks.child(row);
        }
        blocks
    }

    pub(super) fn inspector(&self, s: &State, window: &Window, cx: &Context<Self>) -> AnyElement {
        let d = &self.session.current().draft;
        let mut body = v_flex().w_full().gap_2();
        let mut frame = v_flex()
            .p_2()
            .gap_1()
            .w_full()
            .rounded_lg()
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background);
        let mut controls = h_flex().flex_wrap().w_full().gap_2();
        let control = |field: Field, key: &'static str, value: String, dec: bool, inc: bool| {
            let label = t(key);
            let mut line = h_flex().gap_1().min_w_0().child(muted(cx, label.clone()));
            for forward in [false, true] {
                if forward {
                    line = line.child(div().text_sm().child(value.clone()));
                }
                let symbol = if forward { "+" } else { "−" };
                let id = format!("studio-{key}-{}", if forward { "next" } else { "prev" });
                let owner = cx.entity();
                let mut btn = CapsuleBtn::new(
                    ElementId::Name(id.clone().into()),
                    CapsuleBtnVariant::Outline,
                );
                btn.label = Some(symbol.into());
                line = line.child(
                    btn.debug(id)
                        .tip_a11y(format!("{label} · {value} · {symbol}").into())
                        .off(self.busy || if forward { !inc } else { !dec })
                        .on_press(move |_, w, cx| {
                            owner
                                .update(cx, |ed, cx| ed.region(Edit::Adjust(field, forward), w, cx))
                        }),
                );
            }
            line
        };
        let rem = irori_ui::theme::preview_rem(false, d.desktop.typography, cx)
            .unwrap_or_else(|| f32::from(window.rem_size()).max(1.));
        let width =
            irori_packs::scenes::geometry::Viewport::content(f32::from(s.width), rem).usable_rem();
        let blocks = self.preview_blocks(s, cx);
        if let Some(p) = d.desktop.game_page {
            let (wide, side) = p.tracks(width);
            let align = match p.align {
                Align::Start => "addons.studio.start",
                Align::Center => "addons.studio.center",
                Align::End => "addons.studio.end",
            };
            let header = if p.header == Header::Compact {
                "bigpicture.layout.compact"
            } else {
                "bigpicture.layout.cinema"
            };
            let mut bar = h_flex()
                .w_full()
                .px_2()
                .rounded_md()
                .bg(cx.theme().secondary)
                .h(rems(if p.banner && p.header == Header::Cinema {
                    2.6
                } else if p.banner {
                    2.
                } else {
                    1.5
                }));
            bar = match p.align {
                Align::Start => bar.justify_start(),
                Align::Center => bar.justify_center(),
                Align::End => bar.justify_end(),
            };
            let info = if wide {
                "addons.studio.side"
            } else {
                "addons.studio.stacked"
            };
            frame = frame.child(bar.child(format!("{} · {}", t(header), t(info))));
            let aside = v_flex()
                .gap_1()
                .rounded_md()
                .p_1()
                .bg(cx.theme().secondary)
                .child(
                    div()
                        .h(rems(0.6))
                        .w_full()
                        .rounded_md()
                        .bg(cx.theme().border),
                )
                .child(
                    div()
                        .h(rems(0.6))
                        .w(relative(0.65))
                        .rounded_md()
                        .bg(cx.theme().border),
                );
            frame = if wide {
                frame.child(
                    h_flex()
                        .w_full()
                        .items_start()
                        .gap_1()
                        .child(blocks)
                        .child(aside.w(relative(side / width.max(1.)))),
                )
            } else {
                frame.child(blocks).child(aside)
            };
            controls = controls
                .child(control(
                    Field::Header,
                    "addons.studio.flow",
                    t(header).to_string(),
                    true,
                    true,
                ))
                .child(control(
                    Field::Banner,
                    "addons.studio.banner",
                    t(if p.banner {
                        "bigpicture.toggle.on"
                    } else {
                        "bigpicture.toggle.off"
                    })
                    .to_string(),
                    true,
                    true,
                ))
                .child(control(
                    Field::Align,
                    "addons.studio.align",
                    t(align).to_string(),
                    true,
                    true,
                ))
                .child(control(
                    Field::Column,
                    "addons.studio.column",
                    format!("{}%", p.inspector_percent),
                    p.inspector_percent > 25,
                    p.inspector_percent < 40,
                ))
                .child(control(
                    Field::Stack,
                    "addons.studio.stack",
                    format!("{} rem", p.stack_below_rem),
                    p.stack_below_rem > 62,
                    p.stack_below_rem < 95,
                ));
        }
        body = body
            .child(self.preview_widths(s, cx))
            .child(frame)
            .child(controls);
        body.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspector_presets_round_trip_with_bounded_edits_and_history() {
        for preset in [Preset::Cinema, Preset::Compact, Preset::Showcase] {
            let mut design = desktop_project(Design::template().unwrap());
            let page = preset.build().unwrap();
            design.draft.desktop.game_page = Some(page);
            assert!(preset.matches(&design.draft));
            assert!(!page.tracks(60.).0);
            assert!(page.tracks(120.).0);
            let mut session = Session::new(design.clone());
            assert!(session.change(|d| Field::Banner.apply(&mut d.draft, true)));
            assert!(session.step(false));
            assert_eq!(session.current(), &design);
            assert!(session.step(true));
            assert_ne!(session.current(), &design);
            for forward in [false, true] {
                for _ in 0..50 {
                    for field in [Field::Column, Field::Stack, Field::Align] {
                        field.apply(&mut design.draft, forward);
                    }
                }
                let page = design.draft.desktop.game_page.unwrap();
                page.validate().unwrap();
                assert_eq!(
                    (page.inspector_percent, page.stack_below_rem),
                    if forward { (40, 95) } else { (25, 62) }
                );
            }
            let root = tempfile::tempdir().unwrap();
            let path = root.path().join("layout.irori-project.json");
            design.save_new(&path).unwrap();
            assert_eq!(Design::load(&path, false).unwrap(), design);
            let (zip, _) = design.review().unwrap().build_with_preview().unwrap();
            let m = zip.manifest();
            assert_eq!(
                GamePage::read(m.desktop.as_ref().unwrap()).unwrap(),
                design.draft.desktop.game_page
            );
            assert!(m.bigpicture.is_none());
        }
    }
}
