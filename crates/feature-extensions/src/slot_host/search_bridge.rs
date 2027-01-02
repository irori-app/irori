//! Live Command Palette `search` provider protocol and strict item validation.

use std::collections::{HashMap, HashSet};

use irori_extensions::ui_slot::surface::sanitize_clean_text;
use serde_json::Value;

pub const SEARCH_DEBOUNCE_MS: u64 = 250;
pub const SEARCH_TIMEOUT_SECS: u64 = 5;
pub const MAX_SEARCH_QUERY_CHARS: usize = 200;
pub const MAX_SEARCH_ITEMS: usize = 20;
pub const MAX_SEARCH_ARGS_BYTES: usize = 2 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ExtSearchProvider {
    pub ext_id: String,
    pub keyword: String,
    pub label: String,
    pub own_commands: HashSet<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ValidatedSearchItem {
    pub ext_id: String,
    pub id: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub command: String,
    pub args: Option<Value>,
}

pub(crate) fn match_palette_search<'a>(
    raw_input: &str,
    providers: &'a [ExtSearchProvider],
) -> Option<(&'a ExtSearchProvider, String)> {
    let (kw, rest) = raw_input.trim_start().split_once(char::is_whitespace)?;
    let provider = providers
        .iter()
        .find(|p| p.keyword == kw.to_ascii_lowercase())?;
    let q = rest.trim();
    if q.is_empty() {
        return None;
    }
    let truncated: String = q.chars().take(MAX_SEARCH_QUERY_CHARS).collect();
    let clean =
        sanitize_clean_text("search.query", &truncated, MAX_SEARCH_QUERY_CHARS, false).ok()?;
    Some((provider, clean))
}

pub(crate) fn validate_search_items(
    ext_id: &str,
    raw: &Value,
    own_commands: &HashSet<String>,
) -> Vec<ValidatedSearchItem> {
    let Some(arr) = raw.as_array() else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    arr.iter()
        .filter_map(|item| {
            let obj = item.as_object()?;
            let id = sanitize_clean_text("search.id", obj.get("id")?.as_str()?.trim(), 128, false)
                .ok()?;
            let title = sanitize_clean_text(
                "search.title",
                obj.get("title")?.as_str()?.trim(),
                120,
                false,
            )
            .ok()?;
            let cmd = obj.get("command")?.as_str()?;
            if id.is_empty()
                || title.is_empty()
                || !own_commands.contains(cmd)
                || !seen.insert(id.clone())
            {
                return None;
            }
            let subtitle = match obj.get("subtitle") {
                None | Some(Value::Null) => None,
                Some(Value::String(s)) if s.trim().is_empty() => None,
                Some(Value::String(s)) => {
                    Some(sanitize_clean_text("search.subtitle", s.trim(), 240, false).ok()?)
                }
                Some(_) => return None,
            };
            let args = match obj.get("args") {
                None | Some(Value::Null) => None,
                Some(v) if serde_json::to_vec(v).ok()?.len() <= MAX_SEARCH_ARGS_BYTES => {
                    Some(v.clone())
                }
                Some(_) => return None,
            };
            Some(ValidatedSearchItem {
                ext_id: ext_id.to_owned(),
                id,
                title,
                subtitle,
                command: cmd.to_owned(),
                args,
            })
        })
        .take(MAX_SEARCH_ITEMS)
        .collect()
}

pub(crate) fn index_providers(providers: Vec<ExtSearchProvider>) -> Vec<ExtSearchProvider> {
    let mut seen = HashMap::new();
    providers
        .into_iter()
        .filter(|p| seen.insert(p.keyword.clone(), ()).is_none())
        .collect()
}

#[derive(Default, Clone)]
pub(crate) struct ExtSearchGlobal {
    pub providers: Vec<ExtSearchProvider>,
}
impl gpui_kit::Global for ExtSearchGlobal {}

pub(crate) fn set_search_providers(providers: Vec<ExtSearchProvider>, cx: &mut gpui_kit::App) {
    cx.set_global(ExtSearchGlobal {
        providers: index_providers(providers),
    });
}

pub(crate) fn match_registered_search(
    raw_input: &str,
    cx: &gpui_kit::App,
) -> Option<(ExtSearchProvider, String)> {
    if super::is_ext_suppressed(cx) || irori_ui::models::viewer_mode(cx) {
        return None;
    }
    let (p, q) = match_palette_search(raw_input, &cx.try_global::<ExtSearchGlobal>()?.providers)?;
    Some((p.clone(), q))
}

pub(crate) async fn query_provider(
    host: std::sync::Arc<irori_extensions::ExtHostManager>,
    provider: ExtSearchProvider,
    query: String,
    cancel: irori_core::cmd_spec::CancellationToken,
) -> Vec<ValidatedSearchItem> {
    tokio::select! {
        _ = cancel.cancelled() => return Vec::new(),
        _ = tokio::time::sleep(std::time::Duration::from_millis(SEARCH_DEBOUNCE_MS)) => {}
    }
    if cancel.is_cancelled() {
        return Vec::new();
    }
    let payload = serde_json::json!({ "keyword": provider.keyword, "query": query });
    let key = irori_extensions::WorkerKey::default_slot(&provider.ext_id);
    host.invoke_hook_for_slot(
        &key,
        "search.query",
        payload,
        None,
        Some(SEARCH_TIMEOUT_SECS * 1000),
        cancel,
    )
    .await
    .map_or_else(
        |_| Vec::new(),
        |raw| validate_search_items(&provider.ext_id, &raw, &provider.own_commands),
    )
}

pub fn run_search_item_command(
    item: ValidatedSearchItem,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) {
    if super::is_ext_suppressed(cx) || irori_ui::models::viewer_mode(cx) {
        return;
    }
    super::commands::dispatch(
        item.ext_id,
        item.command,
        item.args,
        irori_core::cmd_spec::CancellationToken::new(),
        window,
        cx,
    );
}

#[derive(Default)]
pub struct PaletteExtSearch {
    query: String,
    heading: gpui_kit::SharedString,
    items: Vec<ValidatedSearchItem>,
    cancel: Option<irori_core::cmd_spec::CancellationToken>,
    _task: Option<gpui_kit::Task<()>>,
}

impl PaletteExtSearch {
    pub fn update_query<V: 'static>(
        &mut self,
        raw_query: &str,
        cx: &mut gpui_kit::Context<V>,
        apply: fn(&mut V, &str, Vec<ValidatedSearchItem>, &mut gpui_kit::Context<V>),
    ) {
        if self.query == raw_query {
            return;
        }
        if let Some(old) = self.cancel.take() {
            old.cancel();
        }
        self._task = None;
        self.items.clear();
        let Some((provider, q)) = match_registered_search(raw_query, cx) else {
            self.query.clear();
            return;
        };
        let key = raw_query.to_owned();
        self.query = key.clone();
        self.heading = provider.label.clone().into();
        let cancel = irori_core::cmd_spec::CancellationToken::new();
        self.cancel = Some(cancel.clone());
        let host = irori_ui::backend(cx).ext_host.clone();
        let task = irori_ui::run(cx, async move {
            Ok(query_provider(host, provider, q, cancel).await)
        });
        self._task = Some(cx.spawn(async move |weak, cx| {
            let Ok(items) = task.await else { return };
            if let Err(err) = weak.update(cx, |view, cx| apply(view, &key, items, cx)) {
                tracing::debug!("palette extension search dropped: {err:#}");
            }
        }));
    }

    pub fn apply_results(&mut self, key: &str, items: Vec<ValidatedSearchItem>) -> bool {
        if self.query != key {
            return false;
        }
        self.items = items;
        true
    }

    pub fn results(
        &self,
        raw_query: &str,
    ) -> Option<(gpui_kit::SharedString, &[ValidatedSearchItem])> {
        (self.query == raw_query && !self.items.is_empty())
            .then_some((self.heading.clone(), self.items.as_slice()))
    }
}

#[cfg(test)]
#[path = "search_bridge_tests.rs"]
mod tests;
