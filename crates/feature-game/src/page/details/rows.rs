//! Shared row layout for game details.
use super::*;
/// A plain text value, cut short when it doesn't fit.
pub(super) fn text(value: impl Into<SharedString>) -> AnyElement {
    div().truncate().child(value.into()).into_any_element()
}
