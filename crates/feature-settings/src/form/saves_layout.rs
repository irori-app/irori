//! Dedicated `Game Settings -> Saves` layout ("Less is more"):
//! - Store-aware visibility: cloud save controls render only when the game's
//!   store/build actually supports cloud saves (or an override exists), and
//!   show only the owning store's location editor (`Save folder` on Epic,
//!   `Save locations` on GOG).
//! - Local backups (`Ludusavi`) render once with zero duplicated switches,
//!   capsule actions, and a segmented interval rail (`Off | 15m | 30m | 1h | 2h`).
//! - Adaptive Bento layout capped at `max_w(rems(84.))` (2 columns) or
//!   `max_w(rems(48.))` (single column when non-cloud with 0 backups):
//!   - Epic / GOG with cloud saves: `Local backups` (with integrated history
//!     footer) on the left + unified `Cloud saves` card on the right.
//!   - Non-cloud games with backups: `Local backups` config on the left +
//!     standalone `Backups` history card on the right.
//!   - Non-cloud games with 0 backups (or missing Ludusavi): focused single
//!     column capped at `48 rem` with zero empty cards.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div, rems,
};
use irori_core::Runner;
use irori_ui::i18n::t;
use irori_ui::surface::hairline_color;

use crate::registry::FieldSpec;
use crate::widgets::{CAPSULE_RADIUS, RowState, field_row, group_panel, neutral_pill_tag};

use super::{FormTarget, SettingsForm};

/// Minimum viewport width (in `rem`) for 2-column Saves Bento layout.
const TWO_COL_MIN_REM: f32 = 76.0;

fn saves_card_header(
    title: SharedString,
    badge: Option<SharedString>,
    first_tight: bool,
    cx: &gpui_kit::App,
) -> Div {
    let muted = cx.theme().muted_foreground;
    h_flex()
        .w_full()
        .items_center()
        .gap_2()
        .px_1()
        .pb_2()
        .when(!first_tight, |d| d.pt_4())
        .child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(muted)
                .child(title.to_uppercase()),
        )
        .when_some(badge, |row, tag| row.child(neutral_pill_tag(tag, cx)))
}

fn is_handled_saves_field(spec: &FieldSpec) -> bool {
    matches!(
        spec.path,
        "panel.save-backups"
            | "iroriLudusaviAutoBackup"
            | "iroriLudusaviInterval"
            | "autoSyncSaves"
            | "panel.sync-saves"
            | "savesPath"
            | "gogSaves"
    )
}

impl SettingsForm {
    /// Render the revamped `FieldSection::CloudSaves` per-game layout.
    pub(super) fn render_saves_layout(
        &self,
        fields: &[&'static FieldSpec],
        first_tight: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if !matches!(self.target, FormTarget::Game(_)) || fields.is_empty() {
            return None;
        }
        let find = |path: &str| fields.iter().copied().find(|f| f.path == path);
        let has_local = find("panel.save-backups").is_some()
            || find("iroriLudusaviAutoBackup").is_some()
            || find("iroriLudusaviInterval").is_some();
        let has_cloud = find("autoSyncSaves").is_some()
            || find("panel.sync-saves").is_some()
            || find("savesPath").is_some()
            || find("gogSaves").is_some();

        let (ludusavi_missing, has_history, backup_count) = self
            .save_backups_panel
            .as_ref()
            .map(|p| {
                let r = p.read(cx);
                (r.is_missing(), r.has_history(), r.backup_count())
            })
            .unwrap_or((false, false, 0));

        let show_standalone_history = !has_cloud && has_history && !ludusavi_missing;

        let local_card = has_local.then(|| {
            self.render_local_backups_card(
                fields,
                ludusavi_missing,
                !show_standalone_history,
                first_tight,
                window,
                cx,
            )
        });
        let right_card = if has_cloud {
            self.render_cloud_saves_card(fields, first_tight, window, cx)
        } else if show_standalone_history {
            self.render_standalone_history_card(backup_count, first_tight, cx)
        } else {
            None
        };

        let extra_fields: Vec<&'static FieldSpec> = fields
            .iter()
            .copied()
            .filter(|f| !is_handled_saves_field(f))
            .collect();
        let extra_card = (!extra_fields.is_empty()).then(|| {
            let border = hairline_color(cx);
            extra_fields
                .into_iter()
                .enumerate()
                .fold(group_panel(cx), |card, (ix, spec)| {
                    card.child(
                        div()
                            .when(ix > 0, |d| d.border_t_1().border_color(border))
                            .child(self.render_field(spec, true, window, cx)),
                    )
                })
        });

        if local_card.is_none() && right_card.is_none() && extra_card.is_none() {
            return None;
        }

        let viewport_rem =
            f32::from(irori_ui::style::visible_size(window).width) / f32::from(window.rem_size());
        let has_both = local_card.is_some() && right_card.is_some();
        let two_col = viewport_rem >= TWO_COL_MIN_REM && has_both;

        let body: AnyElement = if two_col {
            h_flex()
                .w_full()
                .max_w(rems(84.))
                .gap_5()
                .items_start()
                .children(local_card.map(|c| v_flex().flex_1().min_w_0().child(c)))
                .children(right_card.map(|c| v_flex().flex_1().min_w_0().child(c)))
                .into_any_element()
        } else {
            let capped = !has_both;
            v_flex()
                .w_full()
                .when(capped, |d| d.max_w(rems(48.)))
                .gap_4()
                .children(local_card)
                .children(right_card)
                .into_any_element()
        };

        Some(v_flex().w_full().gap_4().child(body).children(extra_card))
    }

    fn render_saves_field_row(
        &self,
        spec: &'static FieldSpec,
        label_override: Option<SharedString>,
        stacked: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let disabled_reason = self.disabled_reason(spec);
        let disabled = disabled_reason.is_some();
        let path = spec.path;
        let overridden = self.is_overridden(spec);
        let changed_from_default = self.is_changed_from_default(spec);
        let reset = (overridden || changed_from_default).then(|| {
            Button::new(ElementId::Name(format!("reset-{path}").into()))
                .debug_selector(move || format!("reset-{path}"))
                .ghost()
                .xsmall()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::RotateCcw)
                .tooltip(t("settings.field.use_default"))
                .on_click(
                    cx.listener(move |this, _, window, cx| this.reset_field(path, window, cx)),
                )
                .into_any_element()
        });
        let tooltip = spec.tooltip_text();
        let mut row = RowState {
            label: label_override.unwrap_or_else(|| spec.label_text()),
            help: self.field_help(spec),
            tooltip: (!tooltip.is_empty()).then(|| (SharedString::new_static(path), tooltip)),
            // Card headers carry the store / Ludusavi context so rows stay uncluttered.
            tag: None,
            reset,
            changed_from_default,
            disabled_reason,
            error: self.errors.get(path).cloned(),
            stacked,
            ..RowState::default()
        };
        let control = self.render_control(spec, disabled, false, Some(&mut row), window, cx);
        let highlighted = self.highlighted_field == Some(path);
        let theme = cx.theme();
        field_row(row, control, cx)
            .id(ElementId::Name(format!("row-{path}").into()))
            .debug_selector(move || format!("row-{path}"))
            .when(highlighted, |d| {
                d.rounded(theme.radius)
                    .bg(theme.primary.opacity(0.14))
                    .border_1()
                    .border_color(theme.primary.opacity(0.45))
            })
            .into_any_element()
    }

    fn render_local_backups_card(
        &self,
        fields: &[&'static FieldSpec],
        ludusavi_missing: bool,
        include_embedded_history: bool,
        first_tight: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let find = |path: &str| fields.iter().copied().find(|f| f.path == path);
        let border = hairline_color(cx);
        let mut rows: Vec<AnyElement> = Vec::new();

        if find("panel.save-backups").is_some()
            && let Some(panel) = &self.save_backups_panel
        {
            let summary = panel.read(cx).render_summary(panel.clone(), cx);
            rows.push(
                div()
                    .id("row-panel.save-backups")
                    .debug_selector(|| "row-panel.save-backups".into())
                    .w_full()
                    .child(summary)
                    .into_any_element(),
            );
        }

        if !ludusavi_missing {
            if let Some(spec) = find("iroriLudusaviAutoBackup") {
                rows.push(self.render_saves_field_row(
                    spec,
                    Some(t("settings.saves.after_session_short")),
                    false,
                    window,
                    cx,
                ));
            }
            if let Some(spec) = find("iroriLudusaviInterval") {
                rows.push(self.render_saves_field_row(
                    spec,
                    Some(t("settings.saves.while_playing_short")),
                    true,
                    window,
                    cx,
                ));
            }
            if include_embedded_history
                && let Some(panel) = &self.save_backups_panel
                && let Some(hist) = panel.read(cx).render_history(panel.clone(), true, cx)
            {
                rows.push(hist);
            }
        }

        let card = rows
            .into_iter()
            .enumerate()
            .fold(group_panel(cx), |panel, (ix, el)| {
                panel.child(
                    div()
                        .when(ix > 0, |d| d.border_t_1().border_color(border))
                        .child(el),
                )
            });

        v_flex()
            .w_full()
            .min_w_0()
            .child(saves_card_header(
                t("settings.group.local_backups"),
                Some(SharedString::new_static("Ludusavi")),
                first_tight,
                cx,
            ))
            .child(card)
    }

    fn render_standalone_history_card(
        &self,
        backup_count: usize,
        first_tight: bool,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let panel = self.save_backups_panel.as_ref()?;
        let history = panel.read(cx).render_history(panel.clone(), false, cx)?;
        let badge = (backup_count > 0).then(|| SharedString::from(backup_count.to_string()));
        Some(
            v_flex()
                .w_full()
                .min_w_0()
                .child(saves_card_header(
                    t("settings.group.backups"),
                    badge,
                    first_tight,
                    cx,
                ))
                .child(group_panel(cx).child(history)),
        )
    }

    fn render_cloud_saves_card(
        &self,
        fields: &[&'static FieldSpec],
        first_tight: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let find = |path: &str| fields.iter().copied().find(|f| f.path == path);
        let border = hairline_color(cx);
        let mut rows: Vec<AnyElement> = Vec::new();

        if let Some(spec) = find("autoSyncSaves") {
            rows.push(self.render_saves_field_row(
                spec,
                Some(t("settings.saves.auto_sync_short")),
                false,
                window,
                cx,
            ));
        }
        if let Some(spec) = find("panel.sync-saves")
            && let Some(view) = self.panels.get(spec.path)
        {
            rows.push(
                div()
                    .id("row-panel.sync-saves")
                    .debug_selector(|| "row-panel.sync-saves".into())
                    .w_full()
                    .px_4()
                    .py_3()
                    .child(view.clone())
                    .into_any_element(),
            );
        }
        if let Some(spec) = find("savesPath") {
            rows.push(self.render_saves_field_row(spec, None, true, window, cx));
        }
        if let Some(spec) = find("gogSaves") {
            rows.push(self.render_launch_pair_section(spec, cx));
        }

        if rows.is_empty() {
            return None;
        }

        let store_badge = match &self.target {
            FormTarget::Game(id) => match id.runner {
                Runner::Legendary => Some(SharedString::new_static("Epic")),
                Runner::Gog => Some(SharedString::new_static("GOG")),
                other => Some(SharedString::new_static(other.store_name())),
            },
            _ => None,
        };

        let card = rows
            .into_iter()
            .enumerate()
            .fold(group_panel(cx), |panel, (ix, el)| {
                panel.child(
                    div()
                        .when(ix > 0, |d| d.border_t_1().border_color(border))
                        .child(el),
                )
            });

        Some(
            v_flex()
                .w_full()
                .min_w_0()
                .child(saves_card_header(
                    t("settings.group.cloud_saves"),
                    store_badge,
                    first_tight,
                    cx,
                ))
                .child(card),
        )
    }
}
