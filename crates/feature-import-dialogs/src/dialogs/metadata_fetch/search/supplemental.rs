//! Optional VNDB and Wikipedia candidate discovery.
use super::*;
pub(super) async fn vn_candidates(
    b: &Backend,
    query: &str,
    enabled: bool,
) -> anyhow::Result<Vec<Candidate>> {
    if !enabled {
        return Ok(Vec::new());
    }
    Ok::<_, anyhow::Error>(
        b.metadata
            .search_vndb(query)
            .await?
            .into_iter()
            .map(|n| {
                let mut bundle = ResolvedBundle {
                    title: n.title.clone(),
                    year: n.release_year(),
                    developer: (!n.developers.is_empty()).then(|| n.developers.join(", ")),
                    release_date: n.release_date.clone(),
                    description: n.description.clone(),
                    screenshots: n.screenshots.iter().map(|i| i.url.clone()).collect(),
                    vndb_id: Some(n.id.clone()),
                    source_label: n.url(),
                    ..Default::default()
                };
                bundle.art[0] = n
                    .cover
                    .as_ref()
                    .map(|i| FetchedArt::new(i.url.clone(), "VNDB"));
                Candidate {
                    source: FetchSource::Vndb,
                    title: n.title.clone(),
                    year: n.release_year(),
                    subtitle: Some(if n.platforms.is_empty() {
                        n.id
                    } else {
                        format!("{} · {}", n.id, n.platforms.join(", ").to_uppercase())
                    }),
                    thumb_url: n.cover.map(|i| i.thumbnail),
                    ready: Some(Box::new(bundle)),
                    ..Default::default()
                }
            })
            .collect(),
    )
}
pub(super) async fn wiki_candidates(
    b: &Backend,
    query: &str,
    enabled: bool,
) -> anyhow::Result<Vec<Candidate>> {
    if !enabled {
        return Ok(Vec::new());
    }
    Ok::<_, anyhow::Error>(
        b.metadata
            .search_wikipedia(query, None)
            .await?
            .into_iter()
            .map(|w| Candidate {
                source: FetchSource::Wikipedia,
                title: w.title.clone(),
                year: w.year,
                subtitle: Some(format!("Wikipedia · {}", w.language)),
                ready: Some(Box::new(ResolvedBundle {
                    title: w.title,
                    year: w.year,
                    description: Some(w.description),
                    source_label: w.url.clone(),
                    wiki_url: Some(w.url),
                    ..Default::default()
                })),
                ..Default::default()
            })
            .collect(),
    )
}
