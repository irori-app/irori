//! Shared metadata helpers for Settings -> Advanced (`art_cache_limit_label`).

use gpui_kit::SharedString;
use irori_ui::i18n::t;

/// Human-readable label for `AppSettings::art_cache_limit` (in megabytes).
pub(crate) fn art_cache_limit_label(limit_mb: u32) -> SharedString {
    match limit_mb {
        0 => t("settings.option.art_cache_limit.0"),
        512 => t("settings.option.art_cache_limit.512"),
        1024 => t("settings.option.art_cache_limit.1024"),
        2048 => t("settings.option.art_cache_limit.2048"),
        5120 => t("settings.option.art_cache_limit.5120"),
        10240 => t("settings.option.art_cache_limit.10240"),
        other if other >= 1024 && other.is_multiple_of(1024) => {
            format!("{} GB", other / 1024).into()
        }
        other => format!("{other} MB").into(),
    }
}

#[cfg(test)]
mod tests;
