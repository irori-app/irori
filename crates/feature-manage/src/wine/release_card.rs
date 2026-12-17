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
use irori_ui::theme::UiColors;
use irori_ui::wine_installs::{cancel_install, release_key, start_install};

use super::ui::{PillTone, eid, muted_xs, pill, pill_btn, release_tile, render_op};
use super::{WineManagerView, sources};
use crate::common::{row_between, title_sm};
use crate::format;

fn action_button(
    running: bool,
    installed: bool,
    has_update: bool,
    primary_install: bool,
    key: &str,
    release: &Release,
) -> Option<Button> {
    if running {
        let cancel_key = key.to_string();
        return Some(
            pill_btn("cancel", t("manage.wine.cancel"))
                .outline()
                .on_click(move |_, _, cx| cancel_install(&cancel_key, cx)),
        );
    }
    if installed && !has_update {
        return None;
    }
    let rel = release.clone();
    let (id, icon, label, primary) = if has_update {
        ("update", IconName::RefreshCw, t("manage.wine.update"), true)
    } else {
        (
            "install",
            IconName::Download,
            t("manage.wine.install"),
            primary_install,
        )
    };
    Some(
        pill_btn(id, label)
            .icon(icon)
            .map(|b| if primary { b.primary() } else { b.outline() })
            .on_click(move |_, _, cx| {
                start_install(rel.clone(), false, cx);
            }),
    )
}

impl WineManagerView {
    pub(super) fn render_release(
        &self,
        kind: ReleaseKind,
        release: &Release,
        searching: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let radius = cx.theme().radius;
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
        let primary_btn =
            action_button(op.is_some(), installed, has_update, featured, &key, release);

        if featured {
            let actionable = !installed || has_update;
            let (bg, border) = if actionable {
                (c.primary.opacity(0.08), c.primary.opacity(0.35))
            } else {
                (c.success.opacity(0.06), c.success.opacity(0.28))
            };
            let notes_btn = op.is_none().then_some(notes_url).flatten().map(|url| {
                pill_btn(eid("notes-btn", &key), t("manage.wine.release_notes"))
                    .ghost()
                    .icon(IconName::FileText)
                    .on_click(move |_, _, cx| cx.open_url(&url))
            });
            let actions = h_flex()
                .gap_1p5()
                .items_center()
                .flex_shrink_0()
                .children(notes_btn)
                .children(primary_btn);
            let head = h_flex()
                .gap_1p5()
                .flex_wrap()
                .items_center()
                .child(title_sm(release.version.clone()).min_w_0())
                .child(pill(
                    t("manage.wine.tag.rolling_channel"),
                    if actionable {
                        PillTone::Primary
                    } else {
                        PillTone::Neutral
                    },
                    false,
                    cx,
                ))
                .when(installed && !has_update, |h| {
                    h.child(pill(
                        t("manage.wine.tag.installed"),
                        PillTone::Success,
                        true,
                        cx,
                    ))
                });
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
                        .rounded(radius)
                        .bg(bg)
                        .border_1()
                        .border_color(border)
                        .child(
                            h_flex()
                                .w_full()
                                .gap_3()
                                .flex_wrap()
                                .items_center()
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .gap_1()
                                        .child(head)
                                        .when(!meta.is_empty(), |col| {
                                            col.child(muted_xs(meta, cx))
                                        }),
                                )
                                .child(actions),
                        )
                        .children(op.as_ref().map(|l| render_op(l, cx))),
                )
                .into_any_element();
        }

        let actions: AnyElement = primary_btn
            .map(IntoElement::into_any_element)
            .unwrap_or_else(|| {
                pill(t("manage.wine.tag.installed"), PillTone::Success, true, cx).into_any_element()
            });
        let head = h_flex()
            .gap_1p5()
            .flex_wrap()
            .items_center()
            .child(
                div()
                    .min_w_0()
                    .text_xs()
                    .font_semibold()
                    .truncate()
                    .child(release.version.clone()),
            )
            .when(latest, |h| {
                h.child(pill(
                    t("manage.wine.tag.rolling_channel"),
                    PillTone::Primary,
                    false,
                    cx,
                ))
            });
        let notes_link = notes_url.map(|url| {
            Link::new(eid("notes", &key)).href(url).child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .child(Icon::new(IconName::FileText).xsmall())
                    .child(t("manage.wine.release_notes")),
            )
        });
        release_tile(installed, cx)
            .id(eid("release", &key))
            .debug_selector(move || format!("wine-capsule-{key}"))
            .h_full()
            .justify_between()
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap_0p5()
                    .child(head)
                    .when(!meta.is_empty(), |col| col.child(muted_xs(meta, cx))),
            )
            .children(op.as_ref().map(|l| render_op(l, cx)))
            .child(
                row_between()
                    .gap_2()
                    .child(div().min_w_0().text_xs().children(notes_link))
                    .child(div().flex_shrink_0().child(actions)),
            )
            .into_any_element()
    }
}
