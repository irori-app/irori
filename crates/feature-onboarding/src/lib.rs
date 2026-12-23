//! Irori onboarding feature: first-run welcome flow, Getting started checklist
//! modal and badge, and empty-library detected game sources.

mod i18n;
mod onboarding;
#[cfg(test)]
mod ui_tests;

pub(crate) use irori_ui::manage_common as common;

pub use onboarding::found::{FoundSourcesView, found_sources_view};
pub use onboarding::hub::{GettingStartedBadge, open_getting_started};
pub use onboarding::{
    OnboardingEvent, OnboardingView, mark_onboarding_done, should_show_onboarding,
};

/// Register `manage.` translations for Onboarding surfaces.
pub fn init(_cx: &mut gpui_kit::App) {
    i18n::register();
}
