use super::*;
use serde_json::json;

fn rows(rows: serde_json::Value) -> Index {
    let payload = json!({"results":{"bindings":rows}});
    Index::parse(&serde_json::to_vec(&payload).unwrap(), unix_now()).unwrap()
}
fn row(id: u32, steam: u32, source: &str, score: &str, date: &str) -> serde_json::Value {
    json!({"item":{"value":format!("http://www.wikidata.org/entity/Q{id}")},
           "steam":{"value":steam.to_string()},"source":{"value":source},"score":{"value":score},
           "at":{"value":date},"name":{"value":"Yes, Your Grace"},"release":{"value":"2020-03-06"}})
}

#[test]
fn dated_average_and_windows_metacritic_survive_cache_round_trip() {
    let index = rows(json!([
        row(1, 10, "oc", "92/100", "2025"),
        row(1, 10, "oc", "89/100", "2022"),
        row(1, 10, "oc", "97%", "2026"),
        row(1, 10, "mc", "81/100", "2022"),
        row(1, 10, "mc", "101/100", "2026")
    ]));
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("wd.json");
    json_store::write_compact(&path, &index).unwrap();
    let index = read(&path).unwrap();
    let g = GameInfo {
        runner: Some(Runner::Steam),
        app_name: "10".into(),
        ..Default::default()
    };
    let s = index.lookup(&g, Some(10), None, None).unwrap();
    assert_eq!(
        (s.metacritic, s.opencritic, s.igdb),
        (Some(81), Some(92), None)
    );
    assert!(QUERY.contains("pq:P459 wd:Q114712322"));
    assert!(QUERY.contains("pq:P400 wd:Q1406"));
    assert!(QUERY.contains("p:P2725/pq:P12727"));
}
#[test]
fn title_requires_matching_year_no_contradiction_and_unique_item() {
    let first = row(1, 10, "oc", "90/100", "2025");
    let g = GameInfo {
        title: "Yes Your Grace".into(),
        runner: Some(Runner::Legendary),
        ..Default::default()
    };
    let index = rows(json!([first]));
    assert!(index.lookup(&g, None, None, None).is_none());
    assert!(index.lookup(&g, None, Some(2019), None).is_none());
    assert!(index.lookup(&g, Some(11), Some(2020), None).is_none());
    assert!(index.lookup(&g, None, Some(2020), None).is_some());
    let index = rows(json!([first, row(2, 20, "oc", "84/100", "2022")]));
    assert!(index.lookup(&g, None, Some(2020), None).is_none());
    assert!(index.lookup(&g, Some(10), Some(2020), None).is_some());
}
#[test]
fn gog_qualifier_and_xbox_id_match_even_when_renamed() {
    let mut item = row(1, 10, "oc", "90/100", "2025");
    item["gog"] = json!({"value":"1234567890"});
    item["ms"] = json!({"value":"9fff00"});
    let index = rows(json!([item]));
    for (runner, id) in [(Runner::Gog, "1234567890"), (Runner::Xbox, "9FFF00")] {
        let g = GameInfo {
            runner: Some(runner),
            app_name: id.into(),
            ..Default::default()
        };
        assert_eq!(
            index.lookup(&g, None, None, None).unwrap().opencritic,
            Some(90)
        );
    }
}
#[test]
fn conflicting_ids_scores_and_empty_payloads_are_rejected() {
    let g = GameInfo {
        runner: Some(Runner::Steam),
        ..Default::default()
    };
    let first = row(1, 10, "oc", "90/100", "2025");
    for second in [
        row(1, 10, "oc", "91/100", "2025"),
        row(2, 10, "oc", "82/100", "2024"),
    ] {
        let index = rows(json!([first, second]));
        assert!(index.lookup(&g, Some(10), None, None).is_none());
    }
    for bad in [
        r#"{"results":{"bindings":[]}}"#,
        "<html>Blocked</html>",
        "{}",
    ] {
        assert!(Index::parse(bad.as_bytes(), 0).is_err());
    }
}
