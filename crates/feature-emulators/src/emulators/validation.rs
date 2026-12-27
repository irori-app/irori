//! Inline corrections for local dialog inputs. The existing services return
//! these validation failures as plain text. Only map known causes, leaving
//! unrelated errors on the normal reporting path.
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    App, Div, InteractiveElement as _, ParentElement as _, Role, Stateful,
    StatefulInteractiveElement as _, Styled as _, div,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, legible};

#[derive(Debug, PartialEq, Eq)]
pub(super) enum FieldError {
    System(String),
    Arguments,
    Program,
    Preserve,
}

impl FieldError {
    pub(super) fn from_error(error: &anyhow::Error) -> Option<Self> {
        let message = error.root_cause().to_string();
        match message.as_str() {
            "unclosed quotation mark in argument list" => Some(Self::Arguments),
            "Paths to preserve must be relative to the portable emulator folder" => {
                Some(Self::Preserve)
            }
            msg if msg.ends_with(" is not a program file") => Some(Self::Program),
            msg => msg.strip_prefix("unknown emulator system ").map(|id| {
                // Only echo compact system identifiers from imported files.
                let id = if (1..=36).contains(&id.len())
                    && id
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b".-_".contains(&c))
                {
                    id
                } else {
                    "…"
                };
                Self::System(id.to_owned())
            }),
        }
    }

    pub(super) fn render(&self, cx: &App) -> Stateful<Div> {
        let (id, message) = match self {
            Self::System(system) => (
                "emulator-system-error",
                t_args(
                    "manage.emulators.catalogs.unknown_system",
                    &[("system", system.as_str())],
                ),
            ),
            Self::Arguments => (
                "emulator-args-error",
                t("manage.emulators.custom.unclosed_quotes"),
            ),
            Self::Program => (
                "emulator-program-error",
                t("manage.emulators.source.portable.program_file"),
            ),
            Self::Preserve => (
                "emulator-preserve-error",
                t("manage.emulators.source.portable.relative_path"),
            ),
        };
        let theme = cx.theme();
        div()
            .id(id)
            .debug_selector(move || id.into())
            .role(Role::Alert)
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .text_sm()
            .text_color(legible(
                theme.danger,
                &[theme.background, theme.secondary],
                TEXT_CONTRAST,
                cx,
            ))
            .child(message)
    }
}

#[cfg(test)]
mod tests;
