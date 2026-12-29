//! A timestamp alone cannot tell "no score" from a lost positive cache entry.
//! Keep the answer beside its deadline and let old versions keep reading v1.
use super::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Host {
    Wiki,
    Wikidata,
    Steam,
    GameDb,
    Igdb,
}

impl Source {
    pub fn host(self) -> Host {
        match self {
            Self::Steam(_) => Host::Steam,
            Self::GameDb => Host::GameDb,
            Self::Igdb | Self::IgdbBatch(_) | Self::IgdbTitle(_) => Host::Igdb,
            Self::Wikidata(_) => Host::Wikidata,
            Self::Wiki => Host::Wiki,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
enum Outcome {
    Legacy,
    Found,
    Unrated,
    NoMatch,
    Error,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct Check {
    checked: u64,
    until: u64,
    outcome: Outcome,
    // A failed refresh must not overwrite the last valid response.
    #[serde(default, skip_serializing_if = "ReviewScores::is_empty")]
    saved: ReviewScores,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    saved_at: Option<u64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Pause {
    until: u64,
    strikes: u32,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct History {
    checks: HashMap<String, Check>,
    paused: HashMap<Host, Pause>,
}

impl History {
    pub fn load(path: &std::path::Path) -> Self {
        if let Ok(Some(history)) = json_store::read(path) {
            return history;
        }
        let legacy: Deadlines =
            json_store::read_or_default(&path.with_file_name("score-lookups-v1.json"));
        let now = unix_now();
        let mut history = Self::default();
        for (key, until) in legacy {
            if until <= now {
                continue;
            }
            // A v1 long deadline can refer to a deleted page. The direct
            // providers check disk before HTTP, so replay only uncertain hits.
            if until > now + 86400 && !key.contains(":wiki:") {
                continue;
            }
            history.checks.insert(
                key,
                Check {
                    checked: 0,
                    until,
                    outcome: Outcome::Legacy,
                    saved: ReviewScores::default(),
                    saved_at: None,
                },
            );
        }
        history
    }

    pub fn deadlines(&mut self, now: u64) -> Deadlines {
        self.checks.retain(|_, v| {
            v.until > now || v.saved_at.is_some_and(|at| now.saturating_sub(at) < MONTH)
        });
        self.checks
            .iter()
            .filter(|(_, v)| v.until > now)
            .map(|(k, v)| (k.clone(), v.until))
            .collect()
    }

    pub fn answer(&self, key: &str, now: u64) -> Option<ReviewScores> {
        let check = self.checks.get(key)?;
        check
            .saved_at
            .filter(|at| now.saturating_sub(*at) < MONTH)
            .map(|_| check.saved)
    }

    pub fn paused(&self, host: Host, now: u64) -> bool {
        self.paused.get(&host).is_some_and(|p| p.until > now)
    }

    pub fn next_retry(&self, now: u64, started: u64) -> Option<Duration> {
        self.paused
            .values()
            .map(|p| p.until)
            .chain(
                self.checks
                    .values()
                    .filter(|v| matches!(v.outcome, Outcome::Error))
                    .map(|v| v.until),
            )
            .filter(|d| *d > started)
            .min()
            .map(|d| Duration::from_secs(d.saturating_sub(now).max(1)))
    }

    /// Only failed requests count as strikes. One successful probe resets the backoff.
    pub fn record(
        &mut self,
        host: Host,
        key: String,
        now: u64,
        result: &Answer,
        failures: &mut u8,
        requested: Option<u64>,
    ) -> bool {
        let mut until = deadline(now, result);
        if host == Host::Wikidata && result.is_ok() {
            until = now.saturating_add(7 * 86400);
        }
        let mut stopped = false;
        let mut saved = self.answer(&key, now).unwrap_or_default();
        let mut saved_at = self.checks.get(&key).and_then(|v| v.saved_at);
        let outcome = match result {
            Ok(value) => {
                self.paused.remove(&host);
                *failures = 0;
                match value {
                    Some(s) if !s.is_empty() => {
                        saved.update_from(*s);
                        saved_at = Some(now);
                        Outcome::Found
                    }
                    Some(_) => Outcome::Unrated,
                    None => Outcome::NoMatch,
                }
            }
            Err(_) => {
                *failures = failures.saturating_add(1);

                if requested.is_some() || *failures >= 3 || self.paused.contains_key(&host) {
                    let pause = self.paused.entry(host).or_default();
                    let wait = (RETRY << pause.strikes.min(5))
                        .min(6 * 3600)
                        .max(requested.unwrap_or(0));
                    pause.until = now.saturating_add(wait);
                    pause.strikes = pause.strikes.saturating_add(1);
                    until = pause.until;
                    stopped = true;
                    tracing::warn!(?host, wait, "Pausing background review lookups");
                }
                Outcome::Error
            }
        };
        self.checks.insert(
            key,
            Check {
                checked: now,
                until,
                outcome,
                saved,
                saved_at,
            },
        );
        stopped
    }
}
