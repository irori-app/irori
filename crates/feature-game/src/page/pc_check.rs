//! "Can my PC run it?" above the Requirements tab: the store page's needs
//! compared with this computer's memory, graphics card and processor
//! ([`irori_extras::pc_check`]), with a verdict that says what it couldn't
//! tell. Worked out once when the store page and this computer's details
//! are both read, never per frame.

use gpui_kit::assets::IconName;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Hsla, IntoElement, ParentElement as _, SharedString, Styled as _,
    Window, div, px, rems,
};
use irori_extras::pc_check::{self, Fit, PartCheck, PartKind, PcCheck, ThisPc, Verdict};
use irori_ui::components::{Pill, PillTone, pill_div};
use irori_ui::i18n::t;
use irori_ui::surface::icon_halo;
use irori_ui::theme::UiColors;

use super::GamePage;
use super::ui::{between_row, ghost_icon_btn, sm, tag_pill, trunc_sm, trunc_xs};

/// What this computer has, from the system details Irori reads once.
async fn this_pc() -> ThisPc {
    let info = irori_runtime::sysinfo::get(false).await;
    // Vulkan reports exact model names on Linux (e.g. "AMD Radeon RX 9070 XT
    // (RADV GFX1201)") where pci.ids often groups several SKUs under one ID.
    let mut gpus: Vec<String> = info
        .vulkan
        .devices
        .iter()
        .map(|(name, _)| name.clone())
        .filter(|name| !pc_check::is_software_gpu(name))
        .collect();
    gpus.extend(
        info.gpus
            .iter()
            .filter_map(|g| g.device_name.clone().or_else(|| g.vendor_name.clone())),
    );
    ThisPc {
        memory_bytes: info.memory.total,
        cpu: info.cpu.model.clone(),
        cpu_threads: info.cpu.cores,
        gpus,
    }
}

/// The verdict's text and colour.
pub(super) fn verdict_tag(verdict: Verdict) -> Tag {
    let (tag, key) = match verdict {
        Verdict::Recommended => (Tag::success(), "game.pc_check.verdict.recommended"),
        Verdict::Minimum => (Tag::warning(), "game.pc_check.verdict.minimum"),
        Verdict::Below => (Tag::danger(), "game.pc_check.verdict.below"),
        Verdict::Unknown => (Tag::secondary(), "game.pc_check.verdict.unknown"),
    };
    tag_pill(tag, t(key))
}

fn verdict_visual(verdict: Verdict, cx: &App) -> (IconName, Hsla) {
    let theme = cx.theme();
    match verdict {
        Verdict::Recommended => (IconName::ShieldCheck, theme.success),
        Verdict::Minimum => (IconName::CircleCheck, theme.warning),
        Verdict::Below => (IconName::TriangleAlert, theme.danger),
        Verdict::Unknown => (IconName::CircleQuestionMark, theme.muted_foreground),
    }
}

fn part_label(kind: PartKind) -> SharedString {
    t(match kind {
        PartKind::Memory => "game.pc_check.part.memory",
        PartKind::Graphics => "game.pc_check.part.graphics",
        PartKind::Processor => "game.pc_check.part.processor",
    })
}

fn part_icon(kind: PartKind) -> IconName {
    match kind {
        PartKind::Memory => IconName::MemoryStick,
        PartKind::Graphics => IconName::Gpu,
        PartKind::Processor => IconName::Cpu,
    }
}

/// How the part compares, in one short word.
fn fit_text(part: &PartCheck) -> (SharedString, Option<IconName>) {
    match (part.at_minimum, part.at_recommended) {
        (Fit::Short, _) => (t("game.pc_check.fit.below"), Some(IconName::CircleX)),
        (_, Fit::Meets) => (
            t("game.pc_check.fit.recommended"),
            Some(IconName::CircleCheck),
        ),
        (Fit::Meets, _) => (t("game.pc_check.fit.minimum"), Some(IconName::CircleCheck)),
        (Fit::NotGiven, Fit::Short) => (t("game.pc_check.fit.below_recommended"), None),
        _ => (
            t("game.pc_check.fit.unknown"),
            Some(IconName::CircleQuestionMark),
        ),
    }
}

/// The target requirement line shown under the tier bar so the user can see
/// what their hardware was measured against.
fn target_line(part: &PartCheck) -> Option<String> {
    let (label_key, value) = if part.at_minimum == Fit::Short || part.recommended.is_none() {
        (
            "game.info.requirements_minimum",
            part.minimum.as_deref().or(part.recommended.as_deref())?,
        )
    } else {
        (
            "game.info.requirements_recommended",
            part.recommended.as_deref()?,
        )
    };
    let clean = value.trim();
    (!clean.is_empty()).then(|| format!("{}: {clean}", t(label_key)))
}

impl GamePage {
    /// Read this computer's details for the comparison, once.
    pub(super) fn load_this_pc(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.this_pc.is_some() {
            return;
        }
        let task = irori_ui::run(cx, async move { Ok(this_pc().await) });
        self.spawn_task(
            task,
            |this, res, _, _| {
                if let Ok(pc) = res {
                    this.this_pc = Some(pc);
                    this.refresh_pc_check();
                }
            },
            window,
            cx,
        );
    }

    /// Compare again when the store page or this computer's details change.
    pub(super) fn refresh_pc_check(&mut self) {
        self.pc_check = match (self.extra.ready(), &self.this_pc) {
            (Some(extra), Some(pc)) => pc_check::check(&extra.requirements, pc),
            _ => None,
        };
    }

    /// The comparison card, when the page names any part it compares.
    pub(super) fn render_pc_check(&self, cx: &App) -> Option<AnyElement> {
        let check = self.pc_check.as_ref()?;
        let c = UiColors::of(cx);
        let theme = cx.theme();
        let tip = summary(check);
        let (v_icon, v_tone) = verdict_visual(check.verdict, cx);
        let cols = check.parts.len().clamp(1, 3) as u16;
        let card_bg = c
            .secondary
            .opacity(if theme.mode.is_dark() { 0.42 } else { 0.55 });
        Some(
            v_flex()
                .w_full()
                .p_3p5()
                .gap_3()
                .rounded(theme.radius_lg)
                .bg(card_bg)
                .border_1()
                .border_color(c.hairline)
                .child(
                    between_row()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2p5()
                                .flex_wrap()
                                .min_w_0()
                                .child(icon_halo(v_icon, v_tone, rems(1.85), cx))
                                .child(sm(t("game.pc_check.title"), c.fg).font_bold())
                                .child(verdict_tag(check.verdict))
                                .when_some(check.system.clone(), |row, sys| {
                                    row.child(Pill::neutral(sys.into()))
                                }),
                        )
                        .child(ghost_icon_btn("pc-check-info", IconName::Info, tip)),
                )
                .child(
                    div()
                        .w_full()
                        .grid()
                        .grid_cols(cols)
                        .gap_2p5()
                        .children(check.parts.iter().map(|p| part_tile(p, &c, cx))),
                )
                .into_any_element(),
        )
    }
}

/// What the verdict rests on, honestly.
fn summary(check: &PcCheck) -> SharedString {
    let mut text = t(if check.partial {
        "game.pc_check.partial"
    } else {
        "game.pc_check.rough"
    })
    .to_string();
    if let Some(system) = &check.system {
        text.push(' ');
        text.push_str(&irori_ui::i18n::t_args(
            "game.pc_check.system",
            &[("system", system)],
        ));
    }
    text.into()
}

fn part_tile(part: &PartCheck, c: &UiColors, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let dark = theme.mode.is_dark();
    let (fit, icon) = fit_text(part);
    let accent = match (part.at_minimum, part.at_recommended) {
        (Fit::Short, _) => c.danger,
        (_, Fit::Meets) => c.success,
        (Fit::Meets, _) => c.warning,
        _ => c.muted,
    };
    let track = c.fg.opacity(if dark { 0.11 } else { 0.10 });
    let (min_bar, rec_bar) = match (part.at_minimum, part.at_recommended) {
        (Fit::Short, _) => (c.danger.opacity(0.85), track),
        (_, Fit::Meets) => (c.success, c.success),
        (Fit::Meets, _) => (c.warning, track),
        (Fit::NotGiven, Fit::Short) => (track, c.warning.opacity(0.65)),
        _ => (track, track),
    };
    let known = part.have.is_some();
    let have = part
        .have
        .clone()
        .unwrap_or_else(|| t("game.pc_check.have_unknown").to_string());
    let tile_bg = c.bg.opacity(if dark { 0.42 } else { 0.72 });
    v_flex()
        .min_w_0()
        .p_3()
        .gap_2()
        .rounded(theme.radius)
        .bg(tile_bg)
        .border_1()
        .border_color(c.hairline)
        .child(
            between_row()
                .child(
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .min_w_0()
                        .child(icon_halo(part_icon(part.kind), accent, rems(1.6), cx))
                        .child(trunc_xs(part_label(part.kind), c.muted).font_semibold()),
                )
                .child(pill_div(fit, PillTone::Custom(accent), icon, false, cx).max_w(rems(11.))),
        )
        .child(
            trunc_sm(have, if known { c.fg } else { c.muted })
                .w_full()
                .font_bold(),
        )
        .child(
            h_flex()
                .w_full()
                .gap_1p5()
                .child(div().flex_1().h(px(4.)).rounded_full().bg(min_bar))
                .child(div().flex_1().h(px(4.)).rounded_full().bg(rec_bar)),
        )
        .when_some(target_line(part), |col, target| {
            col.child(trunc_xs(target, c.muted).w_full())
        })
        .into_any_element()
}

/// Split a multiline store requirement text into `(label, value)` pairs plus
/// any standalone note lines (e.g. "Requires a 64-bit processor...").
fn split_requirement_lines(text: &str) -> (Vec<(&str, &str)>, Vec<&str>) {
    let mut fields = Vec::new();
    let mut notes = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some((label, value)) = line.split_once([':', '：']) {
            let label = label.trim();
            let value = value.trim();
            if !label.is_empty() && !value.is_empty() && label.chars().count() <= 32 {
                fields.push((label, value));
                continue;
            }
        }
        notes.push(line);
    }
    (fields, notes)
}

struct SpecRow {
    label: String,
    minimum: String,
    recommended: String,
}

struct SpecSection {
    heading: Option<String>,
    notes: Vec<String>,
    rows: Vec<SpecRow>,
}

/// Flatten store requirements into aligned row-by-row sections. Multi-field
/// system blocks (like Steam's `Windows` block) expand so Minimum and
/// Recommended line up row for row; per-part rows (GOG/Epic) stay one row each.
fn requirement_sections(requirements: &[irori_core::Requirement]) -> Vec<SpecSection> {
    let mut sections: Vec<SpecSection> = Vec::new();
    let mut flat_rows: Vec<SpecRow> = Vec::new();

    let flush_flat = |sections: &mut Vec<SpecSection>, flat: &mut Vec<SpecRow>| {
        if !flat.is_empty() {
            sections.push(SpecSection {
                heading: None,
                notes: Vec::new(),
                rows: std::mem::take(flat),
            });
        }
    };
    for req in requirements {
        let (min_fields, min_notes) = split_requirement_lines(&req.minimum);
        let (rec_fields, rec_notes) = split_requirement_lines(&req.recommended);
        if min_fields.len() > 1 || rec_fields.len() > 1 {
            flush_flat(&mut sections, &mut flat_rows);
            let mut rows: Vec<SpecRow> = min_fields
                .iter()
                .map(|(label, value)| SpecRow {
                    label: (*label).to_string(),
                    minimum: (*value).to_string(),
                    recommended: rec_fields
                        .iter()
                        .find(|(rl, _)| rl.eq_ignore_ascii_case(label))
                        .map_or_else(String::new, |(_, rv)| (*rv).to_string()),
                })
                .collect();
            for (label, value) in &rec_fields {
                if !rows.iter().any(|r| r.label.eq_ignore_ascii_case(label)) {
                    rows.push(SpecRow {
                        label: (*label).to_string(),
                        minimum: String::new(),
                        recommended: (*value).to_string(),
                    });
                }
            }
            let mut notes: Vec<String> = Vec::new();
            for note in min_notes.into_iter().chain(rec_notes) {
                if !notes.iter().any(|n| n.eq_ignore_ascii_case(note)) {
                    notes.push(note.to_string());
                }
            }
            let title = req.title.trim();
            sections.push(SpecSection {
                heading: (!title.is_empty()).then(|| title.to_string()),
                notes,
                rows,
            });
        } else {
            flat_rows.push(SpecRow {
                label: req.title.clone(),
                minimum: req.minimum.trim().to_string(),
                recommended: req.recommended.trim().to_string(),
            });
        }
    }
    flush_flat(&mut sections, &mut flat_rows);
    sections
}

impl GamePage {
    pub(super) fn render_requirements(&self, cx: &App) -> AnyElement {
        let Some(extra) = self.extra.ready() else {
            return div().into_any_element();
        };
        let c = UiColors::of(cx);
        let theme = cx.theme();
        let zebra = c
            .secondary
            .opacity(if theme.mode.is_dark() { 0.24 } else { 0.42 });
        let sections = requirement_sections(&extra.requirements);
        let single_heading = sections
            .first()
            .filter(|_| sections.len() == 1)
            .and_then(|s| s.heading.clone());
        let cell = |value: &str| {
            let empty = value.is_empty();
            div()
                .flex_1()
                .min_w_0()
                .text_color(if empty { c.muted } else { c.fg })
                .child(if empty {
                    SharedString::new_static("-")
                } else {
                    SharedString::from(value.to_owned())
                })
        };

        let header = h_flex()
            .w_full()
            .gap_4()
            .px_3p5()
            .py_2p5()
            .bg(c.secondary.opacity(0.65))
            .text_xs()
            .font_bold()
            .text_color(c.muted)
            .child(
                div()
                    .w(rems(8.5))
                    .flex_shrink_0()
                    .truncate()
                    .child(single_heading.clone().unwrap_or_default()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(t("game.info.requirements_minimum")),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(t("game.info.requirements_recommended")),
            );

        let sep_row = || {
            h_flex()
                .w_full()
                .px_3p5()
                .border_t_1()
                .border_color(c.hairline)
                .text_xs()
        };
        let mut body_rows: Vec<AnyElement> = Vec::new();
        let mut row_index = 0usize;
        for section in &sections {
            if single_heading.is_none()
                && let Some(heading) = &section.heading
            {
                body_rows.push(
                    sep_row()
                        .py_1p5()
                        .bg(c.secondary.opacity(0.45))
                        .font_bold()
                        .text_color(c.fg)
                        .child(heading.clone())
                        .into_any_element(),
                );
            }
            for row in &section.rows {
                body_rows.push(
                    sep_row()
                        .gap_4()
                        .py_2()
                        .items_start()
                        .when(row_index % 2 == 1, |el| el.bg(zebra))
                        .child(
                            div()
                                .w(rems(8.5))
                                .flex_shrink_0()
                                .font_semibold()
                                .text_color(c.muted)
                                .child(row.label.clone()),
                        )
                        .child(cell(&row.minimum))
                        .child(cell(&row.recommended))
                        .into_any_element(),
                );
                row_index += 1;
            }
            if !section.notes.is_empty() {
                body_rows.push(
                    sep_row()
                        .py_2()
                        .bg(c.secondary.opacity(0.22))
                        .text_color(c.muted)
                        .child(section.notes.join(" · "))
                        .into_any_element(),
                );
            }
        }

        let table = v_flex()
            .w_full()
            .rounded(theme.radius_lg)
            .overflow_hidden()
            .border_1()
            .border_color(c.hairline)
            .child(header)
            .children(body_rows);
        v_flex()
            .gap_3p5()
            .children(self.render_pc_check(cx))
            .child(table)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::requirement_sections;

    #[test]
    fn requirement_sections_aligns_steam_multiline_specs_row_for_row() {
        let reqs = vec![irori_core::Requirement {
            title: "Windows".into(),
            minimum: "Requires a 64-bit processor\nOS: Windows 10\nMemory: 6 GB RAM\nGraphics: GTX 660"
                .into(),
            recommended:
                "Requires a 64-bit processor\nOS: Windows 10\nMemory: 8 GB RAM\nGraphics: GTX 1060\nDirectX: Version 12"
                    .into(),
        }];
        let sections = requirement_sections(&reqs);
        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0].heading.as_deref(), Some("Windows"));
        assert_eq!(sections[0].notes, vec!["Requires a 64-bit processor"]);
        assert_eq!(sections[0].rows.len(), 4);
        assert_eq!(sections[0].rows[1].label, "Memory");
        assert_eq!(sections[0].rows[1].minimum, "6 GB RAM");
        assert_eq!(sections[0].rows[1].recommended, "8 GB RAM");
        assert_eq!(sections[0].rows[3].label, "DirectX");
        assert_eq!(sections[0].rows[3].minimum, "");
        assert_eq!(sections[0].rows[3].recommended, "Version 12");
    }
}
