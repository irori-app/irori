//! Primitive label, section, scope, and choice types for the settings registry.

use gpui_kit::SharedString;
use irori_ui::i18n::t;
use serde_json::Value;

/// Text shown for a registry item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Label {
    /// A translation key.
    Key(&'static str),
    /// Shown as written in every language (brand names, numbers, flags,
    /// language names).
    Verbatim(&'static str),
}

impl Label {
    /// The text in the interface language.
    pub fn text(self) -> SharedString {
        match self {
            Label::Key(key) => t(key),
            Label::Verbatim(s) => SharedString::new_static(s),
        }
    }

    /// The English text.
    pub fn english(self) -> &'static str {
        match self {
            Label::Key(key) => crate::i18n::english(key),
            Label::Verbatim(s) => s,
        }
    }
}

/// Where a field is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FieldSection {
    /// Application paths, updates, tray, integrations, downloads.
    General,
    /// Theme, interface size and motion.
    Appearance,
    /// Helper binaries, controller timing, diagnostics and maintenance actions.
    Advanced,
    /// Wine/Proton, prefix, sync primitives, translation layers.
    Wine,
    /// GameMode, overlays, frame limits, gamescope.
    Performance,
    /// Graphics card, frame generation, upscaler upgrades, shader cache.
    Gpu,
    /// Arguments, wrappers, environment, scripts.
    Launch,
    /// Cloud save synchronisation and Ludusavi backups of one game.
    CloudSaves,
    /// One game's cover, background and logo.
    Artwork,
    /// Ludusavi, which backs up the saves of every game.
    Saves,
    /// What the controller's buttons do, the pointer, repeat timing, Big
    /// Picture's button and the in-game overlay.
    Controller,
}

impl FieldSection {
    /// Sections of the shared launch-settings form, in display order.
    pub const GAME: [FieldSection; 6] = [
        FieldSection::Wine,
        FieldSection::Performance,
        FieldSection::Gpu,
        FieldSection::Launch,
        FieldSection::CloudSaves,
        FieldSection::Artwork,
    ];

    /// Sections holding application-wide fields.
    pub const APP: [FieldSection; 5] = [
        FieldSection::General,
        FieldSection::Controller,
        FieldSection::Appearance,
        FieldSection::Advanced,
        FieldSection::Saves,
    ];

    /// Translation key of the section heading.
    pub fn label_key(self) -> &'static str {
        match self {
            FieldSection::General => "settings.section.general",
            FieldSection::Appearance => "settings.section.appearance",
            FieldSection::Advanced => "settings.section.advanced",
            FieldSection::Wine => "settings.section.wine",
            FieldSection::Performance => "settings.section.performance",
            FieldSection::Gpu => "settings.section.gpu",
            FieldSection::Launch => "settings.section.launch",
            FieldSection::CloudSaves => "settings.section.game_saves",
            FieldSection::Saves => "settings.page.backup",
            FieldSection::Artwork => "settings.section.artwork",
            FieldSection::Controller => "settings.section.controller",
        }
    }

    /// Section heading in the interface language.
    pub fn label(self) -> SharedString {
        t(self.label_key())
    }

    /// Whether the section belongs to the launch-settings form.
    pub fn is_game(self) -> bool {
        Self::GAME.contains(&self)
    }
}

/// Which settings context shows a field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Application-wide settings only.
    App,
    /// Game defaults and per-game settings.
    Shared,
    /// Per-game settings only.
    GameOnly,
}

/// Input conversion of a text field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextKind {
    /// Free text stored as a string.
    Plain,
    /// A string of at most `max_len` ASCII digits (empty allowed).
    Digits { max_len: usize },
    /// An unsigned number stored as a JSON number.
    Number { min: u32, max: u32 },
    /// A directory path, with a folder picker.
    Directory,
    /// A file path, with a file picker.
    File,
    /// A secret: masked and never shown back in full.
    Secret,
}

/// A value offered by a choice field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChoiceValue {
    Str(&'static str),
    Num(u64),
    /// JSON `false` (Heroic's spelling of "none" for `steamRuntime`).
    False,
    /// JSON `null` (unset `Option<T>` meaning Auto / default).
    Null,
}

impl ChoiceValue {
    pub fn to_json(self) -> Value {
        match self {
            ChoiceValue::Str(s) => Value::String(s.to_string()),
            ChoiceValue::Num(n) => Value::from(n),
            ChoiceValue::False => Value::Bool(false),
            ChoiceValue::Null => Value::Null,
        }
    }

    /// Whether a stored value selects this option. `null` and `false` both
    /// mean "none".
    pub fn matches(self, value: &Value) -> bool {
        match (self, value) {
            (ChoiceValue::False, Value::Bool(false) | Value::Null) => true,
            (ChoiceValue::Null, Value::Null) => true,
            (ChoiceValue::Str(s), Value::String(v)) => s == v,
            (ChoiceValue::Num(n), Value::Number(v)) => v.as_u64() == Some(n),
            _ => false,
        }
    }

    /// Stable key used as the select item value.
    pub fn key(self) -> String {
        match self {
            ChoiceValue::Str(s) => format!("s:{s}"),
            ChoiceValue::Num(n) => format!("n:{n}"),
            ChoiceValue::False => "none".into(),
            ChoiceValue::Null => "null".into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChoiceOption {
    pub value: ChoiceValue,
    pub label: Label,
}

pub(crate) const fn opt(value: ChoiceValue, label: Label) -> ChoiceOption {
    ChoiceOption { value, label }
}

pub(super) const fn str_opt(value: &'static str, key: &'static str) -> ChoiceOption {
    opt(ChoiceValue::Str(value), Label::Key(key))
}

pub(super) const fn raw_opt(value: &'static str, label: &'static str) -> ChoiceOption {
    opt(ChoiceValue::Str(value), Label::Verbatim(label))
}

pub(super) const fn num_opt(value: u64, key: &'static str) -> ChoiceOption {
    opt(ChoiceValue::Num(value), Label::Key(key))
}

pub(super) const fn num_raw(value: u64, label: &'static str) -> ChoiceOption {
    opt(ChoiceValue::Num(value), Label::Verbatim(label))
}

pub(super) const fn null_opt(key: &'static str) -> ChoiceOption {
    opt(ChoiceValue::Null, Label::Key(key))
}
