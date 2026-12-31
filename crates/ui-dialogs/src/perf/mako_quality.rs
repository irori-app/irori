//! Round-trip desktop and overlay quality levels without changing the frame target.
use irori_settings_schema::LsfgSettings;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MakoQuality {
    Quality,
    Balanced,
    Performance,
    ExtraPerformance,
    Ultra,
}

impl MakoQuality {
    pub fn from_settings(lsfg: &LsfgSettings) -> Self {
        if lsfg.ultra_performance {
            return Self::Ultra;
        }
        match lsfg.fg_mode.trim().to_ascii_lowercase().as_str() {
            "quality" => Self::Quality,
            "performance" => Self::Performance,
            "extra-performance" => Self::ExtraPerformance,
            "balanced" => Self::Balanced,
            _ if lsfg.performance_mode => Self::Performance,
            _ => Self::Balanced,
        }
    }

    pub fn apply(self, s: &mut LsfgSettings) {
        s.ultra_performance = self == Self::Ultra;
        s.performance_mode = matches!(
            self,
            Self::Performance | Self::ExtraPerformance | Self::Ultra
        );
        s.fg_mode = match self {
            Self::Quality => "quality".into(),
            Self::Performance => "performance".into(),
            Self::ExtraPerformance => "extra-performance".into(),
            Self::Balanced | Self::Ultra => String::new(),
        };
    }
}
