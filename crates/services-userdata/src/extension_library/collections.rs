//! Per-game membership only. Deleting/renaming categories, changing their
//! appearance, or modifying smart rules and pins is outside this permission.
use super::*;

fn valid(name: &str) -> bool {
    !name.is_empty()
        && name.trim() == name
        && name.chars().count() <= 64
        && !name.chars().any(char::is_control)
        && !name.starts_with(['/', '~'])
        && !name.contains(['\\', '@'])
        && !name.contains("://")
}

pub(super) fn list(user: &UserData, key: &str, params: Value) -> Result<Value> {
    let (offset, limit) = serde_json::from_value::<Window>(params)?.bounds()?;
    let mut items = Vec::new();
    let mut total = 0;
    for (name, members) in &user.categories {
        if members.contains(key) && valid(name) {
            if total >= offset && items.len() < limit {
                items.push(name);
            }
            total += 1;
        }
    }
    Ok(json!({"total":total,"items":items}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Membership {
    key: String,
    category: String,
    member: bool,
}

fn apply(user: &mut UserData, edit: Membership) -> Result<bool> {
    let Membership {
        key,
        category,
        member,
    } = edit;
    ensure!(
        valid(&category) && !user.hidden.contains(&key) && !user.removed.contains_key(&key),
        "invalid membership"
    );
    let lower = category.to_lowercase();
    ensure!(
        !user
            .smart_categories
            .values()
            .any(|c| c.name.to_lowercase() == lower),
        "invalid membership"
    );
    let name = user
        .categories
        .keys()
        .find(|name| name.to_lowercase() == lower)
        .cloned()
        .unwrap_or(category);
    if !member {
        return Ok(user
            .categories
            .get_mut(&name)
            .is_some_and(|members| members.remove(&key)));
    }
    if user
        .categories
        .get(&name)
        .is_some_and(|members| members.contains(&key))
    {
        return Ok(false);
    }
    ensure!(
        user.categories.contains_key(&name) || user.categories.len() < 256,
        "category limit"
    );
    ensure!(
        user.categories
            .values()
            .filter(|members| members.contains(&key))
            .count()
            < 64,
        "membership limit"
    );
    Ok(user.categories.entry(name).or_default().insert(key))
}

pub(super) fn update(userdata: &UserDataService, id: &GameId, params: Value) -> Result<Value> {
    let edit: Membership = serde_json::from_value(params)?;
    let mut result = Ok(false);
    userdata.update_if(Some(id), |user| {
        result = apply(user, edit);
        matches!(result, Ok(true))
    });
    let changed = result?;
    Ok(json!({"changed":changed}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, on: bool) -> Membership {
        Membership {
            key: "steam:3".into(),
            category: name.into(),
            member: on,
        }
    }

    #[test]
    fn membership_is_idempotent_and_never_drops_a_category() {
        let mut user = UserData::default();
        assert!(apply(&mut user, entry("Co-op", true)).unwrap());
        assert!(!apply(&mut user, entry("co-op", true)).unwrap());
        user.categories
            .entry("Private".into())
            .or_default()
            .insert("steam:2".into());
        assert_eq!(
            list(&user, "steam:3", json!({"key":"steam:3"})).unwrap(),
            json!({"total":1,"items":["Co-op"]})
        );
        assert!(apply(&mut user, entry("Co-op", false)).unwrap());
        assert!(user.categories["Co-op"].is_empty());
        assert!(user.categories["Private"].contains("steam:2"));
        assert!(!apply(&mut user, entry("Unknown", false)).unwrap());
        assert!(!user.categories.contains_key("Unknown"));
    }

    #[test]
    fn invalid_private_smart_or_excess_memberships_are_denied() {
        let mut user = UserData::default();
        user.smart_categories.insert(
            "s1".into(),
            crate::SmartCategory::new("Recent", Default::default(), vec![], vec![]),
        );
        for name in [
            "recent",
            "",
            " leading",
            "/home/secret",
            "a\nb",
            &"x".repeat(65),
        ] {
            assert!(apply(&mut user, entry(name, true)).is_err());
        }
        user.hidden.insert("steam:3".into());
        assert!(apply(&mut user, entry("Hidden", true)).is_err());
        user.hidden.clear();
        for i in 0..64 {
            assert!(apply(&mut user, entry(&format!("Group {i}"), true)).unwrap());
        }
        assert!(apply(&mut user, entry("Too many", true)).is_err());
        assert_eq!(user.smart_categories["s1"].name, "Recent");
    }
}
