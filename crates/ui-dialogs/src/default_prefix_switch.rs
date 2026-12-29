//! Safe switching of the global default Wine prefix (`Per game` <-> `Shared`,
//! or changing the active shared prefix path), shared by `Settings -> Game
//! defaults` and `Wine Manager -> Prefixes`.
//!
//! When installed Windows games without a per-game `winePrefix` override
//! already have initialized prefixes on disk, prompts the user to keep those
//! games in their current prefixes (`New games only`) or apply the new default
//! to every unpinned game (`All games`).

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _};
use gpui_kit::{App, IntoElement as _, ParentElement as _, SharedString, Styled as _, Window, div};
use irori_services::AffectedDefaultPrefixGame;

use irori_ui::components::{ModalShellSpec, PillTone, open_modal_shell};
use irori_ui::i18n::{t, t_args};
use irori_ui::state::{backend, run_infallible};
use irori_ui::toast::Toast;

/// Callback invoked once a default-prefix switch finishes (`true` if settings
/// were updated, `false` if cancelled or unchanged).
pub type SwitchDoneFn = Box<dyn FnOnce(bool, &mut Window, &mut App)>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SwitchKind {
    ToPerGame,
    ToShared,
    ChangeShared,
}

impl SwitchKind {
    fn of(current_shared: &str, next_shared: Option<&str>) -> Self {
        match (current_shared.trim().is_empty(), next_shared) {
            (_, None) => Self::ToPerGame,
            (true, Some(_)) => Self::ToShared,
            (false, Some(_)) => Self::ChangeShared,
        }
    }

    fn modal_title(self) -> SharedString {
        match self {
            Self::ToPerGame => t("ui.prefix_switch.title_per_game"),
            Self::ToShared => t("ui.prefix_switch.title_shared"),
            Self::ChangeShared => t("ui.prefix_switch.title_change"),
        }
    }
}

/// Format affected game titles concisely (naming up to 3 games before
/// summarizing the remainder).
pub fn format_affected_games(titles: &[String]) -> SharedString {
    match titles {
        [] => SharedString::default(),
        [a] => a.clone().into(),
        [a, b] => t_args("ui.prefix_switch.games_two", &[("first", a), ("second", b)]),
        [a, b, c] => t_args(
            "ui.prefix_switch.games_three",
            &[("first", a), ("second", b), ("third", c)],
        ),
        [a, b, c, rest @ ..] => {
            let count = rest.len().to_string();
            t_args(
                "ui.prefix_switch.games_more",
                &[("first", a), ("second", b), ("third", c), ("count", &count)],
            )
        }
    }
}

fn folder_label(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| path.to_owned())
}

fn finish_switch(
    next_shared_prefix: Option<String>,
    keep_existing: &[AffectedDefaultPrefixGame],
    window: &mut Window,
    cx: &mut App,
) {
    backend(cx).switch_default_wine_prefix(next_shared_prefix.clone(), keep_existing);
    let toast_msg = match next_shared_prefix {
        None => t("ui.prefix_switch.done_per_game"),
        Some(ref path) => {
            let folder = folder_label(path);
            t_args("ui.prefix_switch.done_shared", &[("folder", &folder)])
        }
    };
    window.push_notification(Toast::success(toast_msg).build(cx), cx);
}

fn invoke_done(
    slot: &Rc<RefCell<Option<SwitchDoneFn>>>,
    applied: bool,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(cb) = slot.borrow_mut().take() {
        cb(applied, window, cx);
    }
}

/// Switch the global default Wine prefix (`None` = per-game prefixes,
/// `Some(path)` = shared prefix). Checks off the UI thread for unpinned
/// installed Windows games with initialized prefixes on disk and asks before
/// switching them.
pub fn request_default_prefix_switch(
    next_shared_prefix: Option<String>,
    on_done: Option<SwitchDoneFn>,
    window: &mut Window,
    cx: &mut App,
) {
    let next_clean = next_shared_prefix
        .map(|p| p.trim().to_owned())
        .filter(|p| !p.is_empty());
    let b = backend(cx);
    let current = b.settings.app().game.wine_prefix.trim().to_owned();
    let unchanged = match next_clean.as_deref() {
        None => current.is_empty(),
        Some(next) => current == next,
    };
    if unchanged {
        if let Some(cb) = on_done {
            cb(false, window, cx);
        }
        return;
    }

    let kind = SwitchKind::of(&current, next_clean.as_deref());
    let next_for_check = next_clean.clone();
    let task = run_infallible(cx, async move {
        b.games_affected_by_default_prefix_change(next_for_check.as_deref())
            .await
    });

    window
        .spawn(cx, async move |cx| {
            let affected = task.await.unwrap_or_default();
            if let Err(e) = cx.update(|window, cx| {
                if affected.is_empty() {
                    finish_switch(next_clean, &[], window, cx);
                    if let Some(cb) = on_done {
                        cb(true, window, cx);
                    }
                    return;
                }
                open_switch_modal(kind, next_clean, affected, on_done, window, cx);
            }) {
                tracing::debug!("window closed before prefix switch prompt: {e:#}");
            }
        })
        .detach();
}

fn open_switch_modal(
    kind: SwitchKind,
    next_shared_prefix: Option<String>,
    affected: Vec<AffectedDefaultPrefixGame>,
    on_done: Option<SwitchDoneFn>,
    window: &mut Window,
    cx: &mut App,
) {
    let titles: Vec<String> = affected.iter().map(|g| g.title.clone()).collect();
    let games_text = format_affected_games(&titles);
    let desc = if affected.len() == 1 {
        t_args(
            "ui.prefix_switch.desc_one",
            &[("games", games_text.as_ref())],
        )
    } else {
        t_args(
            "ui.prefix_switch.desc_other",
            &[("games", games_text.as_ref())],
        )
    };

    let done = Rc::new(RefCell::new(on_done));
    let affected = Rc::new(affected);
    let mut spec = ModalShellSpec::new(kind.modal_title(), 30.0);
    spec.icon = Some((IconName::TriangleAlert, PillTone::Warning));
    spec.on_close = Some({
        let done = Rc::clone(&done);
        Rc::new(move |window, cx| invoke_done(&done, false, window, cx))
    });

    let body = {
        let desc = desc.clone();
        Rc::new(move |_: &mut Window, cx: &mut App| {
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(desc.clone())
                .into_any_element()
        })
    };

    let footer = Rc::new(move |_: &mut Window, _: &mut App| {
        let done_cancel = Rc::clone(&done);
        let done_all = Rc::clone(&done);
        let done_new = Rc::clone(&done);
        let next_all = next_shared_prefix.clone();
        let next_new = next_shared_prefix.clone();
        let affected_new = Rc::clone(&affected);

        DialogFooter::new()
            .child(
                Button::new("prefix-switch-cancel")
                    .ghost()
                    .rounded_full()
                    .label(t("ui.prefix_switch.cancel"))
                    .on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        invoke_done(&done_cancel, false, window, cx);
                    }),
            )
            .child(
                Button::new("prefix-switch-all")
                    .outline()
                    .rounded_full()
                    .label(t("ui.prefix_switch.all_games"))
                    .on_click(move |_, window, cx| {
                        finish_switch(next_all.clone(), &[], window, cx);
                        invoke_done(&done_all, true, window, cx);
                        window.close_dialog(cx);
                    }),
            )
            .child(
                Button::new("prefix-switch-new-only")
                    .primary()
                    .rounded_full()
                    .label(t("ui.prefix_switch.new_games_only"))
                    .on_click(move |_, window, cx| {
                        finish_switch(next_new.clone(), affected_new.as_slice(), window, cx);
                        invoke_done(&done_new, true, window, cx);
                        window.close_dialog(cx);
                    }),
            )
            .into_any_element()
    });

    open_modal_shell(spec, body, Some(footer), window, cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_affected_games_handles_one_two_three_and_more() {
        irori_ui::i18n::register(irori_ui::i18n::CATALOGS);
        assert_eq!(format_affected_games(&[]), "");
        assert_eq!(format_affected_games(&["Hades II".into()]), "Hades II");
        assert_eq!(
            format_affected_games(&["Hades II".into(), "Celeste".into()]),
            "Hades II and Celeste"
        );
        assert_eq!(
            format_affected_games(&["Hades II".into(), "Celeste".into(), "Cuphead".into()]),
            "Hades II, Celeste, and Cuphead"
        );
        assert_eq!(
            format_affected_games(&[
                "Hades II".into(),
                "Celeste".into(),
                "Cuphead".into(),
                "Silksong".into(),
                "Balatro".into(),
            ]),
            "Hades II, Celeste, Cuphead, and 2 more"
        );
    }

    #[test]
    fn switch_kind_classifies_transitions() {
        assert_eq!(SwitchKind::of("", Some("/p/Default")), SwitchKind::ToShared);
        assert_eq!(SwitchKind::of("/p/Default", None), SwitchKind::ToPerGame);
        assert_eq!(
            SwitchKind::of("/p/Default", Some("/p/Shared2")),
            SwitchKind::ChangeShared
        );
    }
}
