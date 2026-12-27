//! Review a validated local file. Cancellation drops the bytes without writing.
use std::collections::HashSet;

use gpui_kit::{AnyElement, uniform_list};
use irori_engines::EngineManifest;

use super::*;

pub(super) struct CatalogReview {
    pub(super) raw: String,
    pub(super) available: usize,
    name: SharedString,
    rows: Rc<Vec<ReviewRow>>,
}

struct ReviewRow {
    title: SharedString,
    id: SharedString,
    skip: bool,
}

impl CatalogReview {
    pub(super) fn new(name: String, raw: String, entries: Vec<EngineManifest>) -> Self {
        let mut ids: HashSet<_> = irori_engines::engines()
            .iter()
            .map(|entry| entry.id.clone())
            .collect();
        let rows: Vec<_> = entries
            .into_iter()
            .map(|entry| ReviewRow {
                skip: !ids.insert(entry.id.clone()),
                title: entry.name.into(),
                id: entry.id.into(),
            })
            .collect();
        Self {
            raw,
            available: rows.iter().filter(|row| !row.skip).count(),
            name: name.into(),
            rows: Rc::new(rows),
        }
    }

    pub(super) fn render(
        &self,
        busy: bool,
        window: &Window,
        cx: &mut Context<CatalogsDialog>,
    ) -> AnyElement {
        let rows = self.rows.clone();
        let height = dialog_scroll_height((rows.len().min(6) as f32) * 3.5, 17., window);
        let list = uniform_list("catalog-review-items", rows.len(), move |range, _, cx| {
            range
                .filter_map(|index| {
                    let entry = rows.get(index)?;
                    let action = if entry.skip {
                        t("manage.emulators.catalogs.skip")
                    } else {
                        t("manage.emulators.catalogs.import")
                    };
                    Some(
                        h_flex()
                            .w_full()
                            .h(rems(3.5))
                            .gap_3()
                            .items_center()
                            .pr_2()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .child(div().text_sm().truncate().child(entry.title.clone()))
                                    .child(muted_xs(entry.id.clone(), cx).truncate()),
                            )
                            .when(entry.skip, |r| {
                                r.debug_selector(move || format!("catalog-review-skip-{index}"))
                            })
                            .child(neutral_pill(action, cx)),
                    )
                })
                .collect()
        })
        .w_full()
        .h(height);
        let count = self.available.to_string();
        let skipped = (self.rows.len() - self.available).to_string();
        v_flex()
            .w_full()
            .gap_3()
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .truncate()
                    .child(self.name.clone()),
            )
            .child(div().text_sm().child(t_args(
                "manage.emulators.catalogs.review",
                &[("count", &count), ("skipped", &skipped)],
            )))
            .child(list)
            .child(
                DialogFooter::new()
                    .child(
                        Button::new("catalog-review-cancel")
                            .debug_selector(|| "catalog-review-cancel".into())
                            .outline()
                            .small()
                            .rounded(PILL)
                            .label(t("manage.emulators.cancel"))
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, _, cx| {
                                if !this.busy {
                                    this.review = None;
                                    cx.notify();
                                }
                            })),
                    )
                    .child(
                        Button::new("catalog-review-confirm")
                            .debug_selector(|| "catalog-review-confirm".into())
                            .primary()
                            .small()
                            .rounded(PILL)
                            .icon(IconName::Import)
                            .label(t("manage.emulators.catalogs.import"))
                            .loading(busy)
                            .disabled(busy || self.available == 0)
                            .on_click(cx.listener(|this, _, w, cx| this.confirm_import(w, cx))),
                    ),
            )
            .into_any_element()
    }
}
