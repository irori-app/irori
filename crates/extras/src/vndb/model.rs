//! VNDB's visual novel records as Irori keeps them: the queries that ask
//! for them, the answers read into [`VndbNovel`] (descriptions as plain
//! text, only images VNDB's users flagged safe), matching a library title
//! to a search result and filling a store page's gaps.

use irori_core::ExtraInfo;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::wiki::hltb;

/// What [`fill_extra`] names in the game page.
pub const SOURCE_NAME: &str = "VNDB";
/// VNDB's site, where a novel's page is `<SITE>/<id>`.
pub const SITE: &str = "https://vndb.org";

/// The fields every query asks for: what the game page, the art picker and
/// matching use, nothing more.
pub(crate) const FIELDS: &str = "title,alttitle,titles{title,latin},aliases,platforms,released,\
     description,developers{name},image{url,thumbnail,sexual,violence},\
     screenshots{url,thumbnail,sexual,violence}";

/// Search results asked for at once.
pub(crate) const SEARCH_LIMIT: u32 = 10;
/// Screenshots kept per novel; VNDB lists dozens for some.
const MAX_SCREENSHOTS: usize = 20;

/// An image VNDB's users rated safe to show: no sexual content at all and
/// no more than mild violence.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct VndbImage {
    pub url: String,
    pub thumbnail: String,
}

/// One visual novel as VNDB describes it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct VndbNovel {
    /// VNDB's id, `v17`.
    pub id: String,
    pub title: String,
    /// Its other names: the original script's, romanized ones, aliases.
    pub other_titles: Vec<String>,
    #[serde(default)]
    pub platforms: Vec<String>,
    /// `YYYY-MM-DD`, or as much of it as is known (`YYYY-MM`, `YYYY`).
    pub release_date: Option<String>,
    /// Plain text, spoilers left out.
    pub description: Option<String>,
    pub developers: Vec<String>,
    pub cover: Option<VndbImage>,
    pub screenshots: Vec<VndbImage>,
}

impl VndbNovel {
    pub fn release_year(&self) -> Option<u32> {
        self.release_date.as_deref()?.get(..4)?.parse().ok()
    }

    /// The novel's page on vndb.org.
    pub fn url(&self) -> String {
        format!("{SITE}/{}", self.id)
    }

    /// The number in the id (`17` for `v17`).
    pub fn number(&self) -> Option<u64> {
        self.id.strip_prefix('v')?.parse().ok()
    }
}

/// `text` as a VNDB novel id (`v17`, or `17`), if it is one.
pub fn novel_id(text: &str) -> Option<String> {
    let text = text.trim();
    let digits = text.strip_prefix(['v', 'V']).unwrap_or(text);
    let valid =
        !digits.is_empty() && digits.len() <= 12 && digits.bytes().all(|b| b.is_ascii_digit());
    valid
        .then(|| format!("v{}", digits.trim_start_matches('0')))
        .filter(|id| id.len() > 1)
}

/// The search for novels named like `title`, VNDB's best matches first.
pub(crate) fn search_query(title: &str) -> serde_json::Value {
    json!({
        "filters": ["search", "=", title.trim()],
        "fields": FIELDS,
        "sort": "searchrank",
        "results": SEARCH_LIMIT,
    })
}

/// The query for novel `id` (already checked with [`novel_id`]).
pub(crate) fn novel_query(id: &str) -> serde_json::Value {
    json!({
        "filters": ["id", "=", id],
        "fields": FIELDS,
        "results": 1,
    })
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawTitle {
    title: Option<String>,
    latin: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawProducer {
    name: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawImage {
    url: Option<String>,
    thumbnail: Option<String>,
    sexual: Option<f64>,
    violence: Option<f64>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawNovel {
    id: String,
    title: Option<String>,
    alttitle: Option<String>,
    titles: Vec<RawTitle>,
    aliases: Vec<String>,
    platforms: Vec<String>,
    released: Option<String>,
    description: Option<String>,
    developers: Vec<RawProducer>,
    image: Option<RawImage>,
    screenshots: Vec<RawImage>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Answer {
    results: Vec<RawNovel>,
}

/// An address VNDB serves its images from: HTTPS on vndb.org or one of its
/// hosts (`t.vndb.org`).
fn image_address(url: Option<String>) -> Option<String> {
    let url = url?.trim().to_string();
    let parsed = url::Url::parse(&url).ok()?;
    let host = parsed.host_str()?;
    (parsed.scheme() == "https" && (host == "vndb.org" || host.ends_with(".vndb.org")))
        .then_some(url)
}

impl RawImage {
    /// The image, when its flags say it is safe to show: sexual content
    /// rated 0 and violence at most 1. An image without ratings isn't.
    fn safe(self) -> Option<VndbImage> {
        let sexual = self.sexual?;
        let violence = self.violence?;
        if sexual > 0.0 || violence > 1.0 {
            return None;
        }
        let url = image_address(self.url)?;
        let thumbnail = image_address(self.thumbnail).unwrap_or_else(|| url.clone());
        Some(VndbImage { url, thumbnail })
    }
}

fn nonempty(s: Option<String>) -> Option<String> {
    s.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// VNDB's date when it names at least a year (not `TBA` or `unknown`).
fn release_date(released: Option<String>) -> Option<String> {
    let date = nonempty(released)?;
    let year_known = date.len() >= 4 && date.as_bytes()[..4].iter().all(u8::is_ascii_digit);
    year_known.then_some(date)
}

impl From<RawNovel> for VndbNovel {
    fn from(raw: RawNovel) -> Self {
        let title = nonempty(raw.title).unwrap_or_default();
        let mut other_titles: Vec<String> = Vec::new();
        let names = raw
            .alttitle
            .into_iter()
            .chain(
                raw.titles
                    .into_iter()
                    .flat_map(|t| [t.title, t.latin])
                    .flatten(),
            )
            .chain(raw.aliases);
        for name in names {
            let name = name.trim();
            if !name.is_empty() && name != title && !other_titles.iter().any(|n| n == name) {
                other_titles.push(name.to_string());
            }
        }
        let mut developers: Vec<String> = Vec::new();
        for name in raw.developers.into_iter().filter_map(|p| nonempty(p.name)) {
            if !developers.contains(&name) {
                developers.push(name);
            }
        }
        Self {
            id: novel_id(&raw.id).unwrap_or_default(),
            title,
            other_titles,
            platforms: raw.platforms,
            release_date: release_date(raw.released),
            description: raw
                .description
                .map(|d| plain_text(&d))
                .filter(|d| !d.is_empty()),
            developers,
            cover: raw.image.and_then(RawImage::safe),
            screenshots: raw
                .screenshots
                .into_iter()
                .filter_map(RawImage::safe)
                .take(MAX_SCREENSHOTS)
                .collect(),
        }
    }
}

/// The novels in an API answer.
pub(crate) fn parse_answer(body: &[u8]) -> serde_json::Result<Vec<VndbNovel>> {
    let answer: Answer = serde_json::from_slice(body)?;
    Ok(answer
        .results
        .into_iter()
        .map(VndbNovel::from)
        .filter(|n| !n.id.is_empty())
        .collect())
}

/// A description's formatting codes as plain text: a link's text without
/// its address, spoilers left out, other codes (`[b]`, `[quote]`, `[raw]`…)
/// dropped around what they hold. Blank lines left by removed spoilers
/// close up.
pub fn plain_text(description: &str) -> String {
    let mut out = String::with_capacity(description.len());
    let mut rest = description;
    let mut spoilers = 0usize;
    while let Some((before, after_open)) = rest.split_once('[') {
        if spoilers == 0 {
            out.push_str(before);
        }
        let Some((raw_tag, after)) = after_open.split_once(']') else {
            if spoilers == 0 {
                out.push('[');
                out.push_str(after_open);
            }
            rest = "";
            break;
        };
        let tag = raw_tag.to_ascii_lowercase();
        match tag.as_str() {
            "spoiler" => spoilers += 1,
            "/spoiler" => spoilers = spoilers.saturating_sub(1),
            "b" | "/b" | "i" | "/i" | "u" | "/u" | "s" | "/s" | "quote" | "/quote" | "raw"
            | "/raw" | "code" | "/code" | "/url" => {}
            t if t.starts_with("url=") => {}
            _ => {
                // Not a code: the bracket is part of the text.
                if spoilers == 0 {
                    out.push('[');
                }
                rest = after_open;
                continue;
            }
        }
        rest = after;
    }
    if spoilers == 0 {
        out.push_str(rest);
    }
    let lines: Vec<&str> = out.lines().map(str::trim_end).collect();
    let mut text = String::new();
    let mut blank = false;
    for line in lines {
        if line.trim().is_empty() {
            blank = !text.is_empty();
            continue;
        }
        if blank {
            text.push_str("\n\n");
        } else if !text.is_empty() {
            text.push('\n');
        }
        blank = false;
        text.push_str(line);
    }
    text
}

/// The search result that is the game titled `title`: its title or one of
/// its other names folded like the title (case, punctuation and Roman
/// numerals aside), the one from `year` when several are. Nothing that
/// only looks alike is taken.
pub fn best_match<'a>(
    found: &'a [VndbNovel],
    title: &str,
    year: Option<u32>,
) -> Option<&'a VndbNovel> {
    let wanted = hltb::fold(title);
    if wanted.is_empty() {
        return None;
    }
    let same: Vec<&VndbNovel> = found
        .iter()
        .filter(|n| {
            std::iter::once(&n.title)
                .chain(&n.other_titles)
                .any(|name| hltb::fold(name) == wanted)
        })
        .collect();
    if let [only] = same.as_slice() {
        return Some(*only);
    }
    let year = year?;
    let mut exact = same.into_iter().filter(|n| n.release_year() == Some(year));
    let found = exact.next()?;
    exact.next().is_none().then_some(found)
}

/// Fill what the store page (and IGDB) left empty with what VNDB knows:
/// the description, release date, developers and screenshots. Values
/// already there stay. Returns whether anything was added.
pub fn fill_extra(info: &mut ExtraInfo, novel: &VndbNovel) -> bool {
    let mut filled = false;
    let empty = |s: &Option<String>| s.as_deref().is_none_or(|s| s.trim().is_empty());
    if empty(&info.description)
        && empty(&info.short_description)
        && let Some(text) = &novel.description
    {
        info.description = Some(text.clone());
        filled = true;
    }
    if empty(&info.release_date)
        && let Some(date) = &novel.release_date
    {
        info.release_date = Some(date.clone());
        filled = true;
    }
    if info.developers.is_empty() && !novel.developers.is_empty() {
        info.developers = novel.developers.clone();
        filled = true;
    }
    if info.screenshots.is_empty() && !novel.screenshots.is_empty() {
        info.screenshots = novel.screenshots.iter().map(|s| s.url.clone()).collect();
        filled = true;
    }
    if filled {
        info.note_source(SOURCE_NAME);
    }
    filled
}

#[cfg(test)]
mod tests;
