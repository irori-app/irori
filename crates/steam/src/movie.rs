//! Steam store trailer descriptors (`AppDetails::movies`) and stream URL selection.

use serde::{Deserialize, Deserializer};
use serde_json::Value;

use crate::library::lenient_string;

/// A trailer on the store page. Older pages name MP4 and WebM files by
/// height (`480`, `max`); newer ones name adaptive streams instead.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Movie {
    #[serde(deserialize_with = "lenient_string")]
    pub id: String,
    pub name: String,
    /// A still of the trailer.
    pub thumbnail: String,
    #[serde(deserialize_with = "renditions")]
    pub mp4: Vec<(String, String)>,
    #[serde(deserialize_with = "renditions")]
    pub webm: Vec<(String, String)>,
    /// An HLS playlist of H.264 renditions.
    pub hls_h264: String,
    /// A DASH manifest of H.264 renditions.
    pub dash_h264: String,
    /// The store's pick among several.
    pub highlight: bool,
}

impl Movie {
    /// The address that plays the trailer most cheaply at a small size:
    /// the 480p MP4 or WebM, else a stream (which starts small), else the
    /// largest file. Always `https`: the store still writes some CDN
    /// addresses as `http`, which its CDN also serves securely.
    pub fn stream_url(&self) -> Option<String> {
        self.pick_url([
            rendition(&self.mp4, "480"),
            rendition(&self.webm, "480"),
            Some(self.hls_h264.clone()),
            Some(self.dash_h264.clone()),
            rendition(&self.mp4, "max"),
            rendition(&self.webm, "max"),
        ])
    }

    /// Best adaptive HD address for full-bleed Big Screen backdrops and trailers:
    /// prefers chunked HLS/DASH streams (fast start at 720p/1080p) before `max`
    /// files, falling back to `480` only when no HD stream exists.
    pub fn hd_stream_url(&self) -> Option<String> {
        self.pick_url([
            Some(self.hls_h264.clone()),
            Some(self.dash_h264.clone()),
            rendition(&self.mp4, "max"),
            rendition(&self.webm, "max"),
            rendition(&self.mp4, "480"),
            rendition(&self.webm, "480"),
        ])
    }

    /// The still's address, `https` only.
    pub fn thumbnail_url(&self) -> Option<String> {
        Some(secure(self.thumbnail.trim())).filter(|u| u.starts_with("https://"))
    }

    fn pick_url(&self, candidates: [Option<String>; 6]) -> Option<String> {
        candidates
            .into_iter()
            .flatten()
            .map(|u| secure(u.trim()))
            .find(|u| u.starts_with("https://"))
    }
}

fn rendition(list: &[(String, String)], size: &str) -> Option<String> {
    list.iter().find(|(k, _)| k == size).map(|(_, v)| v.clone())
}

/// `http://` turned into `https://`; anything else as it is.
fn secure(url: &str) -> String {
    match url.strip_prefix("http://") {
        Some(rest) => format!("https://{rest}"),
        None => url.to_string(),
    }
}

/// Files by size: an object of texts; anything else is none.
fn renditions<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<(String, String)>, D::Error> {
    let Value::Object(sizes) = Value::deserialize(d)? else {
        return Ok(Vec::new());
    };
    Ok(sizes
        .into_iter()
        .filter_map(|(k, v)| Some((k, v.as_str()?.to_string())))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hd_stream_url_prefers_adaptive_hd_over_480p() {
        let movie: Movie = serde_json::from_value(serde_json::json!({
            "id": 1,
            "name": "Launch",
            "mp4": {"480": "http://cdn.example/480.mp4", "max": "http://cdn.example/max.mp4"},
            "hls_h264": "https://video.example/master.m3u8",
            "dash_h264": "https://video.example/manifest.mpd"
        }))
        .unwrap();
        assert_eq!(
            movie.stream_url().as_deref(),
            Some("https://cdn.example/480.mp4")
        );
        assert_eq!(
            movie.hd_stream_url().as_deref(),
            Some("https://video.example/master.m3u8")
        );

        let mp4_only = Movie {
            mp4: vec![
                ("480".into(), "http://cdn.example/480.mp4".into()),
                ("max".into(), "http://cdn.example/max.mp4".into()),
            ],
            ..Movie::default()
        };
        assert_eq!(
            mp4_only.hd_stream_url().as_deref(),
            Some("https://cdn.example/max.mp4")
        );
    }
}
