//! Progressive RSS/Atom feed fetching with early preview delivery.

use std::time::Duration;

use futures::stream::{self, StreamExt as _};
use irori_extras::news_feeds::{
    FEED_CONCURRENCY, FEED_TTL, FeedArticle, FeedFetchResult, FeedSource, NewsFeedsConfig,
    dedup_and_sort, enabled_sources, read_cached_source, refresh_source,
};
use tokio::sync::oneshot;

type Preview = oneshot::Sender<Vec<FeedArticle>>;

struct CachedSource {
    source: FeedSource,
    items: Vec<FeedArticle>,
    age: Duration,
}

async fn read_sources(cfg: &NewsFeedsConfig) -> Vec<CachedSource> {
    stream::iter(enabled_sources(cfg))
        .map(|source| async move {
            let (items, age) = read_cached_source(&source.url).await;
            CachedSource { source, items, age }
        })
        .buffered(FEED_CONCURRENCY)
        .collect()
        .await
}

/// Read enabled feeds without using the network.
pub async fn fetch_cached_feeds(cfg: &NewsFeedsConfig) -> Vec<FeedArticle> {
    dedup_and_sort(
        read_sources(cfg)
            .await
            .into_iter()
            .flat_map(|s| s.items)
            .collect(),
    )
}

fn publish(preview: &mut Option<Preview>, articles: impl Iterator<Item = FeedArticle>) {
    if preview.is_some() {
        let items = dedup_and_sort(articles.collect());
        if !items.is_empty()
            && let Some(tx) = preview.take()
        {
            drop(tx.send(items));
        }
    }
}

/// Send at most one preview, using stale articles or the first usable response.
/// Keep the original cache entries for recovery if any request fails.
pub async fn fetch_feeds_with_preview(
    cfg: &NewsFeedsConfig,
    force: bool,
    mut preview: Option<Preview>,
) -> FeedFetchResult {
    let sources = read_sources(cfg).await;
    if force || sources.iter().any(|s| s.age > FEED_TTL) {
        publish(
            &mut preview,
            sources.iter().flat_map(|s| s.items.iter().cloned()),
        );
    } else {
        preview = None;
    }
    let mut results = stream::iter(sources)
        .map(|CachedSource { source, items, age }| async move {
            if !force && age <= FEED_TTL {
                return (source.name, items, false);
            }
            if let Some(parsed) = refresh_source(&source).await {
                return (source.name, parsed, false);
            }
            (source.name, items, true)
        })
        .buffer_unordered(FEED_CONCURRENCY);
    let mut articles = Vec::new();
    let mut failed_sources = Vec::new();
    while let Some((name, items, failed)) = results.next().await {
        if failed {
            failed_sources.push(name);
        }
        publish(&mut preview, items.iter().cloned());
        articles.extend(items);
    }
    failed_sources.sort();
    FeedFetchResult {
        articles: dedup_and_sort(articles),
        failed_sources,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_nonempty_feed_publishes_once_and_deduplicates() {
        let (tx, mut rx) = oneshot::channel();
        let mut preview = Some(tx);
        publish(&mut preview, std::iter::empty());
        assert!(matches!(
            rx.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        ));
        let article = FeedArticle {
            id: "a".into(),
            ..Default::default()
        };
        publish(&mut preview, [article.clone(), article.clone()].into_iter());
        assert_eq!(rx.try_recv().unwrap(), vec![article]);
        assert!(preview.is_none());
    }
}
