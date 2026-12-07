//! Provider-specific critic review scores (Metacritic, OpenCritic, IGDB).

use serde::{Deserialize, Serialize};

/// Critic review scores (1 to 100) keyed by review aggregator.
///
/// Kept alongside [`crate::GameInfo::rating`] so existing aggregated scores
/// remain compatible while provider-specific sorting never falls back across
/// providers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct ReviewScores {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metacritic: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opencritic: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub igdb: Option<u8>,
}

impl ReviewScores {
    /// Whether no provider score is known.
    pub fn is_empty(&self) -> bool {
        self.metacritic.is_none() && self.opencritic.is_none() && self.igdb.is_none()
    }

    /// Whether all three provider scores are known.
    pub fn is_complete(&self) -> bool {
        self.metacritic.is_some() && self.opencritic.is_some() && self.igdb.is_some()
    }

    /// Valid critic score in the `1..=100` range.
    pub fn normalize(score: u8) -> Option<u8> {
        (1..=100).contains(&score).then_some(score)
    }

    /// Parse a numeric score string (e.g. `"86"` from PCGamingWiki) into `1..=100`.
    pub fn parse_score(raw: &str) -> Option<u8> {
        let parsed: u8 = raw.trim().parse().ok()?;
        Self::normalize(parsed)
    }

    /// Record `score` into the slot matching `source` (case-insensitive).
    pub fn set_source(&mut self, source: &str, score: u8) {
        let Some(score) = Self::normalize(score) else {
            return;
        };
        match source.trim().to_ascii_lowercase().as_str() {
            "metacritic" => self.metacritic = Some(score),
            "opencritic" => self.opencritic = Some(score),
            "igdb" => self.igdb = Some(score),
            _ => {}
        }
    }

    /// Fill only missing slots in `self` from `other`.
    pub fn fill_missing(&mut self, other: Self) {
        if self.metacritic.is_none() {
            self.metacritic = other.metacritic.and_then(Self::normalize);
        }
        if self.opencritic.is_none() {
            self.opencritic = other.opencritic.and_then(Self::normalize);
        }
        if self.igdb.is_none() {
            self.igdb = other.igdb.and_then(Self::normalize);
        }
    }

    /// Overwrite slots in `self` with any valid scores present in `other`,
    /// preserving existing values where `other` is `None`.
    pub fn update_from(&mut self, other: Self) {
        if let Some(score) = other.metacritic.and_then(Self::normalize) {
            self.metacritic = Some(score);
        }
        if let Some(score) = other.opencritic.and_then(Self::normalize) {
            self.opencritic = Some(score);
        }
        if let Some(score) = other.igdb.and_then(Self::normalize) {
            self.igdb = Some(score);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serde_skips_empty_fields_and_roundtrips() {
        let empty = ReviewScores::default();
        assert!(empty.is_empty());
        assert!(!empty.is_complete());
        assert_eq!(serde_json::to_string(&empty).unwrap(), "{}");
        assert_eq!(serde_json::from_str::<ReviewScores>("{}").unwrap(), empty);

        let partial = ReviewScores {
            metacritic: Some(92),
            opencritic: None,
            igdb: Some(88),
        };
        let json = serde_json::to_value(partial).unwrap();
        assert_eq!(json, serde_json::json!({"metacritic": 92, "igdb": 88}));
        assert_eq!(
            serde_json::from_value::<ReviewScores>(json).unwrap(),
            partial
        );
    }

    #[test]
    fn parse_and_source_mapping_validate_bounds() {
        assert_eq!(ReviewScores::parse_score(" 86 "), Some(86));
        assert_eq!(ReviewScores::parse_score("100"), Some(100));
        assert_eq!(ReviewScores::parse_score("0"), None);
        assert_eq!(ReviewScores::parse_score("101"), None);
        assert_eq!(ReviewScores::parse_score(""), None);
        assert_eq!(ReviewScores::parse_score("TBD"), None);

        let mut scores = ReviewScores::default();
        scores.set_source("Metacritic", 91);
        scores.set_source("opencritic", 90);
        scores.set_source("IGDB", 87);
        scores.set_source("Unknown", 99);
        scores.set_source("Metacritic", 0);
        assert!(scores.is_complete());
        assert_eq!(
            scores,
            ReviewScores {
                metacritic: Some(91),
                opencritic: Some(90),
                igdb: Some(87),
            }
        );
    }

    #[test]
    fn fill_missing_preserves_existing_while_update_from_replaces_known() {
        let mut base = ReviewScores {
            metacritic: Some(80),
            opencritic: None,
            igdb: None,
        };
        let incoming = ReviewScores {
            metacritic: Some(85),
            opencritic: Some(88),
            igdb: None,
        };
        base.fill_missing(incoming);
        assert_eq!(
            base,
            ReviewScores {
                metacritic: Some(80),
                opencritic: Some(88),
                igdb: None,
            }
        );

        base.update_from(ReviewScores {
            metacritic: Some(85),
            opencritic: None,
            igdb: Some(84),
        });
        assert_eq!(
            base,
            ReviewScores {
                metacritic: Some(85),
                opencritic: Some(88),
                igdb: Some(84),
            }
        );
    }
}
