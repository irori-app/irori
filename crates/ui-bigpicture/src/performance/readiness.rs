//! One availability decision for the launch profile and the in-game drawer.
use gpui_kit::SharedString;
use irori_services::frame_gen::FrameGenToolStatus;
use irori_ui::i18n::{t, t_args};
use irori_ui_dialogs::perf::perf_domain::FrameGenMethod;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Readiness {
    Ready,
    Checking,
    Unavailable,
    Missing(&'static str),
}

impl Readiness {
    pub fn for_method(
        method: FrameGenMethod,
        status: Option<&FrameGenToolStatus>,
        checking: bool,
    ) -> Self {
        use FrameGenMethod::*;
        if matches!(method, Off | SmoothMotion) {
            return Self::Ready;
        }
        if checking {
            return Self::Checking;
        }
        let Some(s) = status else {
            return Self::Unavailable;
        };
        match method {
            LsfgVk if !s.lsfg_vk_installed => Self::Missing("LSFG-VK"),
            LsfgVk if !s.lsfg_dll_found => Self::Missing("Lossless.dll"),
            Mako if !s.mako_installed => Self::Missing("MAKO"),
            Afmf if !s.afmf_installed => Self::Missing("AFMF"),
            _ => Self::Ready,
        }
    }

    pub fn warning(self) -> Option<SharedString> {
        match self {
            Self::Ready => None,
            Self::Checking => Some(t("bigpicture.status.verifying")),
            Self::Unavailable => Some(t("bigpicture.overlay.output_unavailable")),
            Self::Missing("Lossless.dll") => Some(t("bigpicture.perf.conflict.lsfg_dll")),
            Self::Missing(name) => {
                Some(t_args("bigpicture.perf.requires_layer", &[("name", name)]))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_selected_method_is_not_an_installed_layer() {
        use FrameGenMethod::*;
        let mut status = FrameGenToolStatus::default();
        assert_eq!(Readiness::for_method(Off, None, true), Readiness::Ready);
        assert_eq!(
            Readiness::for_method(LsfgVk, None, true),
            Readiness::Checking
        );
        assert_eq!(
            Readiness::for_method(Mako, None, false),
            Readiness::Unavailable
        );
        for method in [LsfgVk, Mako, Afmf] {
            assert!(matches!(
                Readiness::for_method(method, Some(&status), false),
                Readiness::Missing(_)
            ));
        }
        status.lsfg_vk_installed = true;
        assert_eq!(
            Readiness::for_method(LsfgVk, Some(&status), false),
            Readiness::Missing("Lossless.dll")
        );
        status.lsfg_dll_found = true;
        assert_eq!(
            Readiness::for_method(LsfgVk, Some(&status), false),
            Readiness::Ready
        );
    }
}
