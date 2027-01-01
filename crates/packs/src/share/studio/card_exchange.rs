//! Offline `.irori-card` extraction/merging, starter card recipes, and
//! deterministic timeline track transfers.
use std::collections::BTreeMap;
use std::sync::Arc;

use anyhow::{Context as _, Result, ensure};
use irori_pack_scenes::scenes::{
    motion::{Curve, Event, Keyframe, Rule},
    templates::{Templates, validate},
};

/// Built-in starter card templates owned by `crates/packs`.
pub fn starter_cards() -> [Templates; 3] {
    [
        include_str!("cards/arquivo.json"),
        include_str!("cards/cinema.json"),
        include_str!("cards/painel.json"),
    ]
    .map(|s| serde_json::from_str(s).unwrap_or_default())
}

pub fn extract(book: &Templates, key: &str) -> Result<Templates> {
    let recipe = book.definitions.get(key).context("missing component")?;
    let mut card = Templates::default();
    for id in recipe.on.values() {
        card.sequences.insert(
            id.clone(),
            book.sequences.get(id).context("missing sequence")?.clone(),
        );
    }
    card.definitions.insert(key.to_owned(), recipe.clone());
    Ok(card)
}

fn free_key<T: PartialEq>(map: &BTreeMap<String, T>, key: &str, item: &T) -> String {
    if map.get(key).is_none_or(|v| v == item) {
        return key.to_owned();
    }
    let mut n = 2;
    loop {
        let candidate = format!("{}-{n}", key.chars().take(40).collect::<String>());
        if map.get(&candidate).is_none_or(|v| v == item) {
            return candidate;
        }
        n += 1;
    }
}

pub fn merge(mut book: Templates, card: Templates, id: &str) -> Result<(Templates, String)> {
    validate(&card, id)?;
    ensure!(
        card.layouts.is_empty()
            && card.definitions.len() == 1
            && card.sections.is_empty()
            && card.bindings.is_empty(),
        "expected one .irori-card"
    );
    let (key, mut r) = card
        .definitions
        .into_iter()
        .next()
        .context("missing definition")?;
    for name in Arc::make_mut(&mut r).on.values_mut() {
        let rule = card
            .sequences
            .get(name.as_str())
            .context("missing sequence")?;
        *name = free_key(&book.sequences, name, rule);
        book.sequences.insert(name.clone(), rule.clone());
    }
    let key = free_key(&book.definitions, &key, &r);
    book.definitions.insert(key.clone(), r);
    validate(&book, id)?;
    Ok((book, key))
}

/// Retain every target's own effect, gate and channels. Constrain the last
/// arrival to the host event even when the first clip fills its budget.
pub fn cascade(mut tracks: Vec<Rule>, reverse: bool) -> Vec<Rule> {
    if reverse {
        tracks.reverse();
    }
    let last = tracks.len().saturating_sub(1).max(1) as u16;
    for (index, r) in tracks.iter_mut().enumerate() {
        let limit = r.event.limit_ms();
        let step = (limit / 3 / last).max(1);
        r.stagger_ms = 0;
        r.delay_ms = step * index as u16;
        r.duration_ms = r.duration_ms.min(limit - step * last);
    }
    tracks
}

/// End the selected clips together without copying their envelopes.
pub fn rendezvous(mut tracks: Vec<Rule>) -> Vec<Rule> {
    let end = tracks
        .iter()
        .find(|r| r.shared_cover)
        .map(|r| r.duration_ms)
        .or_else(|| tracks.iter().map(|r| r.delay_ms + r.duration_ms).max())
        .unwrap_or(0);
    for track in &mut tracks {
        track.stagger_ms = 0;
        track.duration_ms = track.duration_ms.min(end);
        track.delay_ms = end - track.duration_ms;
    }
    tracks
}

pub fn transfer(source: &Rule, current: &Rule) -> Rule {
    let mut dest = current.clone();
    dest.keyframes.clone_from(&source.keyframes);
    dest.intensity = source.intensity;
    if current.event != Event::Move {
        dest.channels.clone_from(&source.channels);
    }
    if source.curve != Curve::Damped || current.event == Event::Achievement {
        dest.curve = source.curve;
    }
    if current.event.effects().contains(&source.effect) {
        dest.effect = source.effect;
        dest.stagger_ms = source.stagger_ms;
    }
    let total = u32::from(source.duration_ms) + u32::from(source.delay_ms);
    let limit = u32::from(dest.event.limit_ms());
    let fit = |n: u16| (u32::from(n) * limit / limit.max(total)) as u16;
    dest.delay_ms = fit(source.delay_ms);
    dest.duration_ms = fit(source.duration_ms);
    dest
}

pub fn midway(keys: &[Keyframe]) -> (usize, Keyframe) {
    let ends = keys.iter().copied().chain([Keyframe {
        ease: None,
        at: 100,
        value: 100,
    }]);
    let starts = std::iter::once(Keyframe::default()).chain(keys.iter().copied());
    let (i, (left, right)) = starts
        .zip(ends)
        .enumerate()
        .max_by_key(|(i, (l, r))| (r.at - l.at, std::cmp::Reverse(*i)))
        .unwrap_or_default();
    (
        i,
        Keyframe {
            ease: None,
            at: u8::midpoint(left.at, right.at),
            value: u8::midpoint(left.value, right.value),
        },
    )
}
