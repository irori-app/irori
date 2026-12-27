//! Import modal for recompilations discovered from RecompLauncher or Quiver Launcher.

use std::collections::BTreeSet;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{StyledExt as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, rems,
};
#[cfg(not(windows))]
use irori_core::InstallPlatform;
use irori_core::{GameId, Runner};
use irori_ui::backend;
use irori_ui::components::{
    CapsuleBtn, CapsuleBtnVariant, ModalShellSpec, Pill, PillTone, modal_footer, open_modal_shell,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::store_ports::recomp::{ExternalRecomp, ImportedExternalRecomp};
use irori_ui::style::max_h_scroll;
use irori_ui::surface::surface_inset;
use irori_ui::theme::UiColors;

use crate::common::{cap_btn, modal_close_btn, muted_sm, muted_xs, notify_error, notify_success};

use super::recomp_store;

fn format_playtime_short(secs: u64) -> Option<String> {
    let mins = secs / 60;
    if mins == 0 {
        return None;
    }
    let hours = mins / 60;
    let rem = mins % 60;
    if hours > 0 {
        Some(format!("{hours}h {rem}m"))
    } else {
        Some(format!("{rem}m"))
    }
}

type OnImportedFn = Rc<dyn Fn(&mut Window, &mut App)>;

/// Open the modal listing recomps discovered in RecompLauncher and Quiver Launcher.
pub(crate) fn open_external_import_dialog(
    items: Vec<ExternalRecomp>,
    on_imported: OnImportedFn,
    window: &mut Window,
    cx: &mut App,
) {
    crate::i18n::register();
    let selected: BTreeSet<String> = items
        .iter()
        .filter(|e| !e.dismissed)
        .map(|e| e.key.clone())
        .collect();
    let selected = if selected.is_empty() {
        items.iter().map(|e| e.key.clone()).collect()
    } else {
        selected
    };
    let view = cx.new(|_| ExternalImportDialog {
        items,
        selected,
        importing: false,
        on_imported,
    });
    let (body, footer) = (view.clone(), view);
    open_modal_shell(
        ModalShellSpec::new(t("manage.recomps.import.title"), 46.0),
        Rc::new(move |_, _| body.clone().into_any_element()),
        Some(Rc::new(move |_, cx| {
            footer.read(cx).render_footer(&footer, cx)
        })),
        window,
        cx,
    );
}

struct ExternalImportDialog {
    items: Vec<ExternalRecomp>,
    selected: BTreeSet<String>,
    importing: bool,
    on_imported: OnImportedFn,
}

impl ExternalImportDialog {
    fn toggle(&mut self, key: &str, cx: &mut Context<Self>) {
        if !self.selected.remove(key) {
            self.selected.insert(key.to_owned());
        }
        cx.notify();
    }

    fn run_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.importing || self.selected.is_empty() {
            return;
        }
        let Some(store) = recomp_store(cx) else {
            return;
        };
        let keys: Vec<String> = self
            .items
            .iter()
            .filter(|i| self.selected.contains(&i.key))
            .map(|i| i.key.clone())
            .collect();
        if keys.is_empty() {
            return;
        }
        self.importing = true;
        cx.notify();

        let b = backend(cx);
        let on_imported = self.on_imported.clone();
        let task = irori_ui::run(cx, async move {
            let mut count = 0usize;
            let mut last_err: Option<anyhow::Error> = None;
            for key in keys {
                match store.import_external_recomp(&key).await {
                    Ok(imported) => {
                        let b_meta = b.clone();
                        let imp_clone = imported.clone();
                        if let Err(e) = tokio::task::spawn_blocking(move || {
                            apply_imported_recomp_metadata(&b_meta, &imp_clone);
                        })
                        .await
                        {
                            tracing::warn!("applying imported recomp metadata for {key}: {e:#}");
                        }
                        count += 1;
                    }
                    Err(e) => {
                        tracing::warn!("importing external recomp {key}: {e:#}");
                        last_err = Some(e);
                    }
                }
            }
            if count > 0 {
                b.refresh_all(false).await;
            }
            Ok((count, last_err))
        });

        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            if let Err(e) = cx.update(|window, cx| {
                if let Err(err) = this.update(cx, |this, cx| {
                    this.importing = false;
                    cx.notify();
                }) {
                    tracing::debug!("external import dialog closed before completion: {err:#}");
                }
                match result {
                    Ok((count, err)) => {
                        if count > 0 {
                            let msg = if count == 1 {
                                t("manage.recomps.import.done_one")
                            } else {
                                t_args(
                                    "manage.recomps.import.done_other",
                                    &[("count", &count.to_string())],
                                )
                            };
                            notify_success(msg, window, cx);
                            on_imported(window, cx);
                        }
                        if let Some(e) = err {
                            notify_error(t("manage.recomps.import.failed"), &e, window, cx);
                        }
                        if count > 0 {
                            window.close_dialog(cx);
                        }
                    }
                    Err(e) => notify_error(t("manage.recomps.import.failed"), &e, window, cx),
                }
            }) {
                tracing::debug!("window closed before external import finished: {e:#}");
            }
        })
        .detach();
    }

    fn render_footer(&self, entity: &gpui_kit::Entity<Self>, cx: &App) -> AnyElement {
        let count = self.selected.len();
        let importing = self.importing;
        let weak = entity.downgrade();
        let label = if count == 1 {
            t("manage.recomps.import.confirm_one")
        } else {
            t_args(
                "manage.recomps.import.confirm_other",
                &[("count", &count.to_string())],
            )
        };
        let import_btn = CapsuleBtn {
            disabled: importing || count == 0,
            loading: importing,
            ..cap_btn(
                "recomp-import-confirm",
                CapsuleBtnVariant::Primary,
                Some(IconName::Download),
                label,
                move |_, w, cx| {
                    if let Err(e) = weak.update(cx, |this, cx| this.run_import(w, cx)) {
                        tracing::debug!("external import dialog dropped before confirm: {e:#}");
                    }
                },
            )
        }
        .into_any_element();
        let cancel_btn = modal_close_btn(
            "recomp-import-cancel",
            t("manage.recomps.import.cancel"),
            false,
        );
        modal_footer(None, vec![cancel_btn, import_btn], cx)
    }
}

impl Render for ExternalImportDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = UiColors::of(cx);
        let rows: Vec<AnyElement> = self
            .items
            .iter()
            .enumerate()
            .map(|(ix, item)| {
                let checked = self.selected.contains(&item.key);
                let key = item.key.clone();
                let key_row = item.key.clone();
                let mut meta_parts = Vec::new();
                if !item.version.is_empty() {
                    meta_parts.push(item.version.clone());
                }
                if let Some(pt) = format_playtime_short(item.played_secs) {
                    meta_parts.push(pt);
                }
                meta_parts.push(item.folder.display().to_string());
                let subtitle = SharedString::from(meta_parts.join(" · "));

                surface_inset(cx)
                    .id(ElementId::Name(format!("recomp-ext-row-{ix}").into()))
                    .px_3()
                    .py_2p5()
                    .cursor_pointer()
                    .hover(move |s| s.border_color(c.primary.opacity(0.45)))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle(&key_row, cx)))
                    .child(
                        h_flex()
                            .items_center()
                            .gap_3()
                            .child(
                                Checkbox::new(ElementId::Name(
                                    format!("recomp-ext-chk-{ix}").into(),
                                ))
                                .checked(checked)
                                .on_click(cx.listener(move |this, _, _, cx| this.toggle(&key, cx))),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_semibold()
                                                    .truncate()
                                                    .child(SharedString::from(item.title.clone())),
                                            )
                                            .child(Pill::tonal(
                                                SharedString::new_static(item.launcher.label()),
                                                PillTone::Info,
                                            )),
                                    )
                                    .child(muted_xs(subtitle, cx).truncate()),
                            ),
                    )
                    .into_any_element()
            })
            .collect();

        v_flex()
            .w_full()
            .gap_3()
            .child(muted_sm(t("manage.recomps.import.subtitle"), cx))
            .when(rows.is_empty(), |col| {
                col.child(muted_sm(t("manage.recomps.import.empty"), cx))
            })
            .when(!rows.is_empty(), |col| {
                col.child(max_h_scroll(
                    "recomp-import-scroll",
                    rems(24.0),
                    v_flex().gap_2().pr_2().children(rows),
                ))
            })
            .min_h(rems(6.0))
    }
}

/// Apply imported playtime, play sessions, and Wine/Proton prefix settings from
/// an external RecompLauncher or Quiver installation into Irori's backend.
fn apply_imported_recomp_metadata(
    backend: &irori_services::Backend,
    imported: &ImportedExternalRecomp,
) {
    let id = GameId::new(Runner::Recomp, imported.app_name.as_str());
    let key = id.key();

    let mut first_iso: Option<String> = None;
    let mut new_sessions = Vec::new();
    for &(start_secs, duration_secs) in &imported.sessions {
        if let Some(ts) = format_unix_rfc3339(start_secs) {
            if first_iso.as_ref().is_none_or(|cur| ts < *cur) {
                first_iso = Some(ts.clone());
            }
            new_sessions.push(irori_services::sessions::Session {
                game: key.clone(),
                started: ts,
                seconds: duration_secs,
                ..Default::default()
            });
        }
    }
    if !new_sessions.is_empty() {
        let mut all = irori_services::sessions::read_all();
        let mut added = false;
        for sess in new_sessions {
            let exists = all.iter().any(|existing| {
                existing.game == sess.game
                    && existing.started == sess.started
                    && existing.seconds == sess.seconds
            });
            if !exists {
                all.push(sess);
                added = true;
            }
        }
        if added {
            all.sort_by(|a, b| a.started.cmp(&b.started));
            if let Err(e) = irori_services::sessions::replace_all(&all) {
                tracing::warn!(
                    "saving imported recomp sessions for {}: {e:#}",
                    imported.title
                );
            }
        }
    }

    let minutes = imported.played_secs / 60;
    let last_iso = (imported.last_played > 0)
        .then(|| format_unix_rfc3339(imported.last_played))
        .flatten();
    if minutes > 0 || last_iso.is_some() || first_iso.is_some() {
        backend.userdata.update(None, |u| {
            let rec = u.playtime.entry(key.clone()).or_default();
            rec.total_minutes = rec.total_minutes.max(minutes);
            if let Some(last) = &last_iso
                && rec.last_played.as_ref().is_none_or(|cur| last > cur)
            {
                rec.last_played = Some(last.clone());
            }
            if let Some(first) = &first_iso
                && rec.first_played.as_ref().is_none_or(|cur| first < cur)
            {
                rec.first_played = Some(first.clone());
            }
        });
    }

    #[cfg(not(windows))]
    if imported.platform == InstallPlatform::Windows
        && let Some(prefix) = imported.prefix.as_deref()
        && prefix.is_dir()
    {
        let prefix_str = prefix.to_string_lossy().into_owned();
        backend.settings.set_game_value(
            &id,
            "winePrefix",
            Some(serde_json::Value::String(prefix_str)),
        );
    }
}

/// Format a positive Unix timestamp (seconds since 1970-01-01 UTC) as RFC 3339.
fn format_unix_rfc3339(secs: i64) -> Option<String> {
    if secs <= 0 {
        return None;
    }
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;
    let second = rem % 60;
    // Howard Hinnant's civil-from-days algorithm (UTC).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    Some(format!(
        "{year:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}Z"
    ))
}

#[cfg(test)]
mod tests {
    use super::{format_playtime_short, format_unix_rfc3339};

    #[test]
    fn format_unix_rfc3339_handles_epoch_leap_year_and_invalid() {
        assert_eq!(format_unix_rfc3339(0), None);
        assert_eq!(format_unix_rfc3339(-10), None);
        assert_eq!(
            format_unix_rfc3339(1),
            Some("1970-01-01T00:00:01Z".to_owned())
        );
        // 2024-02-29T23:59:59Z (leap day)
        assert_eq!(
            format_unix_rfc3339(1_709_251_199),
            Some("2024-02-29T23:59:59Z".to_owned())
        );
        // 2026-01-01T00:00:00Z
        assert_eq!(
            format_unix_rfc3339(1_767_225_600),
            Some("2026-01-01T00:00:00Z".to_owned())
        );
    }

    #[test]
    fn format_playtime_short_formats_minutes_and_hours() {
        assert_eq!(format_playtime_short(0), None);
        assert_eq!(format_playtime_short(59), None);
        assert_eq!(format_playtime_short(60), Some("1m".to_owned()));
        assert_eq!(format_playtime_short(3_660), Some("1h 1m".to_owned()));
    }
}
