//! Release row & tile renderers for the Wine & Proton catalog pane:
//! featured `-latest` rolling strip (calm green when settled on disk, ember
//! accent when installable or updatable) and borderless numbered release tiles.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::link::Link;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _, div,
};
use irori_runtime::manager::{Release, ReleaseKind};
use irori_ui::i18n::t;
use irori_ui::wine_installs::{cancel_install, release_key, start_install};

use super::ui::{PillTone, eid, muted_color, muted_xs, pill, release_tile, render_op};
use super::{WineManagerView, sources};
use crate::format;

impl WineManagerView {
    pub(super) fn render_release(
        &self,
        kind: ReleaseKind,
        release: &Release,
        searching: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let key = release_key(release);
        let op = self.ops.read(cx).running.get(&key).map(|op| op.snapshot());
        let installed = release.installed();
        let latest = sources::is_latest_release(release);
        let featured = latest && !searching;
        let has_update = installed && release.has_update == Some(true);
        let size = if installed && release.disksize > 0 {
            release.disksize
        } else {
            release.downsize
        };
        let meta = [
            (!release.date.is_empty()).then(|| irori_ui::dates::localized_date(&release.date)),
            format::size(size),
            featured.then(|| sources::source_maintainer(kind).to_string()),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");

        let notes_url = irori_ui::web_url(&release.release_notes_link);

        if featured {
            let actionable = !installed || has_update;
            let (bg, border) = if actionable {
                (theme.primary.opacity(0.08), theme.primary.opacity(0.35))
            } else {
                (theme.success.opacity(0.06), theme.success.opacity(0.28))
            };
            let notes_btn = notes_url.map(|url| {
                Button::new(eid("notes-btn", &key))
                    .ghost()
                    .small()
                    .rounded_full()
                    .icon(IconName::FileText)
                    .label(t("manage.wine.release_notes"))
                    .on_click(move |_, _, cx| cx.open_url(&url))
            });
            let actions: AnyElement = match (&op, installed, has_update) {
                (Some(_), _, _) => {
                    let cancel_key = key.clone();
                    Button::new("cancel")
                        .small()
                        .outline()
                        .rounded_full()
                        .label(t("manage.wine.cancel"))
                        .on_click(move |_, _, cx| cancel_install(&cancel_key, cx))
                        .into_any_element()
                }
                (None, true, true) => {
                    let upd = release.clone();
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .children(notes_btn)
                        .child(
                            Button::new("update")
                                .primary()
                                .small()
                                .rounded_full()
                                .icon(IconName::RefreshCw)
                                .label(t("manage.wine.update"))
                                .on_click(move |_, _, cx| {
                                    start_install(upd.clone(), false, cx);
                                }),
                        )
                        .into_any_element()
                }
                (None, true, false) => h_flex()
                    .gap_1p5()
                    .items_center()
                    .children(notes_btn)
                    .into_any_element(),
                (None, false, _) => {
                    let r = release.clone();
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .children(notes_btn)
                        .child(
                            Button::new("install")
                                .primary()
                                .small()
                                .rounded_full()
                                .icon(IconName::Download)
                                .label(t("manage.wine.install"))
                                .on_click(move |_, _, cx| {
                                    start_install(r.clone(), false, cx);
                                }),
                        )
                        .into_any_element()
                }
            };

            let mut head = h_flex()
                .gap_1p5()
                .flex_wrap()
                .items_center()
                .child(
                    div()
                        .min_w_0()
                        .text_sm()
                        .font_semibold()
                        .truncate()
                        .child(release.version.clone()),
                )
                .child(pill(
                    t("manage.wine.tag.rolling_channel"),
                    if actionable {
                        PillTone::Accent
                    } else {
                        PillTone::Muted
                    },
                    false,
                    cx,
                ));
            if installed && !has_update {
                head = head.child(pill(
                    t("manage.wine.tag.installed"),
                    PillTone::Success,
                    true,
                    cx,
                ));
            }

            let info = v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(head)
                .when(!meta.is_empty(), |col| col.child(muted_xs(meta, cx)));
            return div()
                .w_full()
                .px_3()
                .pt_3()
                .child(
                    v_flex()
                        .id(eid("release", &key))
                        .debug_selector({
                            let key = key.clone();
                            move || format!("wine-rolling-{key}")
                        })
                        .w_full()
                        .px_3p5()
                        .py_2p5()
                        .gap_2()
                        .rounded(theme.radius)
                        .bg(bg)
                        .border_1()
                        .border_color(border)
                        .child(
                            h_flex()
                                .w_full()
                                .gap_3()
                                .flex_wrap()
                                .items_center()
                                .child(info)
                                .child(div().flex_shrink_0().child(actions)),
                        )
                        .children(op.as_ref().map(|l| render_op(l, cx))),
                )
                .into_any_element();
        }

        let actions: AnyElement = match (&op, installed) {
            (Some(_), _) => {
                let cancel_key = key.clone();
                Button::new("cancel")
                    .small()
                    .outline()
                    .rounded_full()
                    .label(t("manage.wine.cancel"))
                    .on_click(move |_, _, cx| cancel_install(&cancel_key, cx))
                    .into_any_element()
            }
            (None, true) => {
                let upd = release.clone();
                if has_update {
                    Button::new("update")
                        .primary()
                        .small()
                        .rounded_full()
                        .icon(IconName::RefreshCw)
                        .label(t("manage.wine.update"))
                        .on_click(move |_, _, cx| {
                            start_install(upd.clone(), false, cx);
                        })
                        .into_any_element()
                } else {
                    pill(t("manage.wine.tag.installed"), PillTone::Success, true, cx)
                        .into_any_element()
                }
            }
            (None, false) => {
                let r = release.clone();
                Button::new("install")
                    .small()
                    .outline()
                    .rounded_full()
                    .icon(IconName::Download)
                    .label(t("manage.wine.install"))
                    .on_click(move |_, _, cx| {
                        start_install(r.clone(), false, cx);
                    })
                    .into_any_element()
            }
        };

        let mut head = h_flex().gap_1p5().flex_wrap().items_center().child(
            div()
                .min_w_0()
                .text_xs()
                .font_semibold()
                .truncate()
                .child(release.version.clone()),
        );
        if latest {
            head = head.child(pill(
                t("manage.wine.tag.rolling_channel"),
                PillTone::Accent,
                false,
                cx,
            ));
        }

        let muted = muted_color(cx);
        let notes_link = notes_url.map(|url| {
            Link::new(eid("notes", &key)).href(url).child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .child(Icon::new(IconName::FileText).xsmall())
                    .child(t("manage.wine.release_notes")),
            )
        });

        let top_block = v_flex()
            .w_full()
            .min_w_0()
            .gap_0p5()
            .child(head)
            .when(!meta.is_empty(), |col| {
                col.child(div().text_xs().text_color(muted).truncate().child(meta))
            });
        let bottom_row = h_flex()
            .w_full()
            .gap_2()
            .items_center()
            .justify_between()
            .child(div().min_w_0().text_xs().children(notes_link))
            .child(div().flex_shrink_0().child(actions));

        release_tile(installed, cx)
            .id(eid("release", &key))
            .debug_selector(move || format!("wine-capsule-{key}"))
            .h_full()
            .justify_between()
            .child(top_block)
            .children(op.as_ref().map(|l| render_op(l, cx)))
            .child(bottom_row)
            .into_any_element()
    }
}
