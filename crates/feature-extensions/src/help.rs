//! Short task guides shared with the website. Parse only on explicit open.
//! Nothing obtained from an extension, theme or error message enters a URL.
use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement as _, SharedString, Styled as _, Window,
    assets::IconName,
    component::{StyledExt as _, h_flex, v_flex},
    div,
};
use irori_ui::{
    components::{
        CapsuleBtn, CapsuleBtnExt as _, ModalShellSpec, close_modal_button, modal_footer,
        open_modal_shell,
    },
    i18n::{language, t},
};
use serde_json::Value;
use std::{cell::Cell, rc::Rc};

const BOOK: &str = include_str!("../../../website/src/data/handbook.json");
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Topic {
    Install,
    Studio,
    Badge,
    Recovery,
    Trust,
    Permissions,
    Build,
    Colors,
    Layout,
    Icons,
    Overlay,
    Options,
    Changes,
    Events,
    Release,
    Terminal,
    Legacy,
    Covers,
    Cards,
}
use Topic::*;
const ORDER: [Topic; 19] = [
    Install,
    Studio,
    Badge,
    Recovery,
    Trust,
    Permissions,
    Build,
    Colors,
    Layout,
    Icons,
    Overlay,
    Options,
    Changes,
    Events,
    Release,
    Terminal,
    Legacy,
    Covers,
    Cards,
];

impl Topic {
    fn id(self) -> &'static str {
        match self {
            Install => "install",
            Studio => "aurora",
            Badge => "badge",
            Recovery => "recovery",
            Trust => "trust",
            Permissions => "permissions",
            Build => "build",
            Colors => "colors",
            Layout => "layout",
            Icons => "icons",
            Overlay => "overlay",
            Options => "options",
            Changes => "unchanged",
            Events => "events",
            Release => "release",
            Terminal => "terminal",
            Legacy => "legacy",
            Covers => "covers",
            Cards => "cards",
        }
    }
    fn url(self, pt: bool) -> String {
        let path = if pt { "pt-br/" } else { "" };
        format!("https://irori.app/docs/addons/{path}#{}", self.id())
    }
    fn find(self, book: &Value, pt: bool) -> Option<&Value> {
        book.get(if pt { "pt-BR" } else { "en" })?
            .as_array()?
            .iter()
            .find(|entry| entry.get("id").and_then(Value::as_str) == Some(self.id()))
    }
}

pub(crate) fn diagnostic(code: &str) -> Topic {
    match code {
        "desktop.game_page" | "bigpicture.home" => Layout,
        "desktop.transitions" | "desktop.overlay" => Overlay,
        _ if code.contains("contrast") => Colors,
        _ => Build,
    }
}

pub(crate) fn button(topic: Topic) -> AnyElement {
    let label = t("settings.about.getting_started");
    let button = if matches!(topic, Install | Permissions) {
        CapsuleBtn::outline("addon-task-help", label).with_icon(IconName::BookOpen)
    } else {
        CapsuleBtn::icon_only("addon-task-help", IconName::CircleQuestionMark, label)
    };
    button
        .xs()
        .debug("addon-task-help")
        .on_press(move |_, w, cx| open(topic, w, cx))
        .into_any_element()
}

fn field(entry: &Value, key: &str) -> SharedString {
    SharedString::from(
        entry
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
    )
}

fn content(book: &Value, pt: bool, selected: &Rc<Cell<Topic>>) -> AnyElement {
    let topic = selected.get();
    let Some(entry) = topic.find(book, pt) else {
        return div().into_any_element();
    };
    let mut body = v_flex()
        .w_full()
        .gap_2()
        .text_sm()
        .child(div().font_semibold().child(field(entry, "title")));
    if entry.get("experimental").and_then(Value::as_bool) == Some(true) {
        body = body.child(div().text_xs().child(t("settings.tag.experimental")));
    }
    for (i, step) in entry
        .get("steps")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .enumerate()
    {
        body = body.child(
            div()
                .whitespace_normal()
                .child(format!("{}. {step}", i + 1)),
        );
    }
    if let Some(commands) = entry.get("commands").and_then(Value::as_str) {
        for (i, cmd) in commands.lines().enumerate() {
            let line = cmd.to_owned();
            let mut copy = CapsuleBtn::new(
                gpui_kit::ElementId::Name(format!("guide-copy-{i}").into()),
                irori_ui::components::CapsuleBtnVariant::Outline,
            );
            copy.label = Some(t("settings.common.copy"));
            body =
                body.child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .whitespace_normal()
                                .child(line.clone()),
                        )
                        .child(copy.xs().debug(format!("guide-copy-{i}")).on_press(
                            move |_, w, cx| {
                                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                                    line.clone(),
                                ));
                                irori_ui::toast::notify_success(t("settings.common.copied"), w, cx);
                            },
                        )),
                );
        }
    }
    for (heading, key) in [
        (
            if pt {
                "Como conferir"
            } else {
                "Check the result"
            },
            "check",
        ),
        (
            if pt {
                "Se não funcionar"
            } else {
                "If it did not work"
            },
            "fix",
        ),
    ] {
        body = body
            .child(div().font_semibold().child(heading))
            .child(div().whitespace_normal().child(field(entry, key)));
    }
    let mut links = h_flex().flex_wrap().gap_2();
    for next in ORDER {
        if next == topic {
            continue;
        }
        if let Some(item) = next.find(book, pt) {
            let selected = selected.clone();
            links = links.child(
                CapsuleBtn::outline(next.id(), field(item, "title"))
                    .debug(format!("guide-go-{}", next.id()))
                    .xs()
                    .on_press(move |_, window, _| {
                        selected.set(next);
                        window.refresh();
                    }),
            );
        }
    }
    body.child(
        div()
            .font_semibold()
            .child(if pt { "Outros guias" } else { "More guides" }),
    )
    .child(links)
    .into_any_element()
}

pub(crate) fn open(topic: Topic, window: &mut Window, cx: &mut App) {
    let pt = language() == "pt_BR";
    let book = match serde_json::from_str::<Value>(BOOK) {
        Ok(book) => book,
        Err(err) => {
            tracing::warn!("bundled guide unavailable: {err}");
            return;
        }
    };
    let selected = Rc::new(Cell::new(topic));
    let body = selected.clone();
    open_modal_shell(
        ModalShellSpec {
            title: if pt {
                "Temas e extensões"
            } else {
                "Themes and extensions"
            }
            .into(),
            width_rems: 38.,

            ..Default::default()
        },
        Rc::new(move |w, _| {
            let limit = irori_ui::components::clamped_modal_height(28., w);
            irori_ui::style::max_h_scroll(
                body.get().id(),
                limit,
                div().w_full().child(content(&book, pt, &body)),
            )
            .into_any_element()
        }),
        Some(Rc::new(move |_, cx| {
            let url = selected.get().url(pt);
            modal_footer(
                None,
                vec![
                    close_modal_button(
                        "addon-help-close",
                        t("manage.addons.catalog.preview_close"),
                    ),
                    CapsuleBtn::outline(
                        "addon-help-site",
                        t("manage.store_window.open_in_browser"),
                    )
                    .with_icon(IconName::ExternalLink)
                    .on_press(move |_, _, cx| cx.open_url(&url))
                    .into_any_element(),
                ],
                cx,
            )
        })),
        window,
        cx,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_offline_topic_has_one_public_fragment_and_a_recovery_path() {
        let book: Value = serde_json::from_str(BOOK).unwrap();
        for (pt, lang) in [(true, "pt-BR"), (false, "en")] {
            assert_eq!(book[lang].as_array().unwrap().len(), ORDER.len());
            let mut ids = std::collections::HashSet::new();
            for topic in ORDER {
                assert!(ids.insert(topic.id()));
                let page = topic.find(&book, pt).unwrap();
                for key in ["title", "check", "fix"] {
                    assert!(!field(page, key).is_empty());
                }
                assert!(!page["steps"].as_array().unwrap().is_empty());
                let url = topic.url(pt);
                assert!(url.starts_with("https://irori.app/docs/addons/"));
                assert!(url.ends_with(&format!("#{}", topic.id())));
                assert!(!url.contains('?'));
            }
        }
    }
    #[test]
    fn untrusted_diagnostic_never_becomes_a_link() {
        assert_eq!(diagnostic("desktop.transitions"), Overlay);
        assert_eq!(diagnostic("desktop.game_page"), Layout);
        assert_eq!(
            diagnostic("PRIVATE?secret=/home/me").url(true),
            "https://irori.app/docs/addons/pt-br/#build"
        );
    }
}
