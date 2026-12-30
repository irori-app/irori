//! The Moonlight client a stream starts a game for, as Sunshine (and Apollo)
//! describe it to the command they run: `SUNSHINE_CLIENT_WIDTH`, `_HEIGHT`,
//! `_FPS` and `_HDR`.

use irori_settings_schema::{EnvVar, GameSettings};
use serde::{Deserialize, Serialize};

/// The streaming client a game was started for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StreamClient {
    pub width: u32,
    pub height: u32,
    /// Frames per second, as the host wrote it ("60", or Apollo's "59.94").
    pub fps: String,
    pub hdr: bool,
}

impl StreamClient {
    /// The client a streaming host described in the variables `var` reads,
    /// when it gave a size.
    pub fn from_env(var: impl Fn(&str) -> Option<String>) -> Option<Self> {
        let number = |name: &str| var(name).and_then(|v| v.trim().parse::<u32>().ok());
        let width = number("SUNSHINE_CLIENT_WIDTH").filter(|w| *w > 0)?;
        let height = number("SUNSHINE_CLIENT_HEIGHT").filter(|h| *h > 0)?;
        let fps = var("SUNSHINE_CLIENT_FPS")
            .map(|v| v.trim().to_string())
            .filter(|v| v.parse::<f32>().is_ok_and(|f| f > 0.0))
            .unwrap_or_default();
        let hdr = var("SUNSHINE_CLIENT_HDR").is_some_and(|v| v.trim() == "true");
        Some(Self {
            width,
            height,
            fps,
            hdr,
        })
    }

    /// The client's frame rate as gamescope takes it: a whole number.
    fn whole_fps(&self) -> Option<String> {
        let fps = self.fps.parse::<f32>().ok()?;
        (fps >= 1.0).then(|| format!("{}", fps.round() as u32))
    }

    /// Fit `settings` to this client: the stream's variables for the game,
    /// and with `match_display`, gamescope's output size, frame limit and
    /// HDR where the game's settings leave them open.
    pub fn apply(&self, settings: &mut GameSettings, match_display: bool) {
        let vars = [
            ("SUNSHINE_CLIENT_WIDTH", self.width.to_string()),
            ("SUNSHINE_CLIENT_HEIGHT", self.height.to_string()),
            ("SUNSHINE_CLIENT_FPS", self.fps.clone()),
            ("SUNSHINE_CLIENT_HDR", self.hdr.to_string()),
        ];
        for (key, value) in vars {
            if value.is_empty() || settings.environment_options.iter().any(|v| v.key == key) {
                continue;
            }
            settings.environment_options.push(EnvVar {
                key: key.into(),
                value,
            });
        }
        let gs = &mut settings.gamescope;
        if !match_display || !gs.is_enabled() {
            return;
        }
        if gs.upscale_width.trim().is_empty() && gs.upscale_height.trim().is_empty() {
            gs.upscale_width = self.width.to_string();
            gs.upscale_height = self.height.to_string();
            if gs.game_width.trim().is_empty() && gs.game_height.trim().is_empty() {
                gs.game_width = self.width.to_string();
                gs.game_height = self.height.to_string();
            }
            gs.enabled = Some(true);
        }
        if !gs.enable_limiter
            && let Some(fps) = self.whole_fps()
        {
            gs.enable_limiter = true;
            gs.fps_limiter = fps;
        }
        if self.hdr && !gs.additional_options.contains("--hdr-enabled") {
            gs.additional_options = format!("{} --hdr-enabled", gs.additional_options)
                .trim()
                .to_string();
        }
    }
}
