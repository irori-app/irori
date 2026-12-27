//! Concise const constructors for settings field specifications.

use super::{FieldKind, FieldSection, FieldSpec, Scope};

pub(crate) const fn app(
    path: &'static str,
    label: &'static str,
    section: FieldSection,
    group: &'static str,
    kind: FieldKind,
) -> FieldSpec {
    FieldSpec::new(path, label, section, group, kind, Scope::App)
}

pub(crate) const fn game(
    path: &'static str,
    label: &'static str,
    section: FieldSection,
    group: &'static str,
    kind: FieldKind,
) -> FieldSpec {
    FieldSpec::new(path, label, section, group, kind, Scope::Shared)
}

pub(crate) const fn game_only(
    path: &'static str,
    label: &'static str,
    section: FieldSection,
    group: &'static str,
    kind: FieldKind,
) -> FieldSpec {
    FieldSpec::new(path, label, section, group, kind, Scope::GameOnly)
}
