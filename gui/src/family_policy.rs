use crate::{apps::AppEntry, family_reports, model::State};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const BAD: &str = "Invalid device policy";

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Control {
    pub id: String,
    pub applied: u64,
    pub routing: Option<LocalRouting>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct LocalRouting {
    pub mode: Mode,
    pub apps: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    All,
    Include,
    Exclude,
}

impl Mode {
    pub fn wire(self) -> &'static str {
        match self { Self::All => "all", Self::Include => "include", Self::Exclude => "exclude" }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub rev: u64,
    pub enabled: Option<bool>,
    pub routing: Option<LocalRouting>,
}

pub fn valid_id(id: &str) -> bool {
    id.len() == 10 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn read(file: &serde_json::Value, id: &str) -> Result<Option<Policy>, &'static str> {
    if !valid_id(id) {
        return Err(BAD);
    }
    let Some(policies) = file.get("devicePolicies") else { return Ok(None) };
    let Some(raw) = policies.as_object().ok_or(BAD)?.get(id) else { return Ok(None) };
    let object = raw.as_object().ok_or(BAD)?;
    if object.values().any(serde_json::Value::is_null) {
        return Err(BAD);
    }
    if let Some(routes) = object.get("routing")
        && routes.as_object().is_none_or(|fields| fields.len() != 2)
    {
        return Err(BAD);
    }
    let p: Policy = serde_json::from_value(raw.clone()).map_err(|_| BAD)?;
    if p.rev == 0 || p.rev > i64::MAX as u64 || (p.enabled.is_none() && p.routing.is_none()) {
        return Err(BAD);
    }
    if let Some(r) = &p.routing {
        let n = r.apps.len();
        if (r.mode == Mode::All && n != 0) || (r.mode != Mode::All && !(1..=100).contains(&n)) {
            return Err(BAD);
        }
        let mut unique = BTreeSet::new();
        if r.apps.iter().any(|id| !is_app_id(id) || !unique.insert(id)) {
            return Err(BAD);
        }
    }
    Ok(Some(p))
}

fn is_app_id(id: &str) -> bool {
    let parts: Vec<_> = id.split('.').collect();
    (2..=10).contains(&parts.len()) && id.len() <= 255 && parts.iter().all(|p| {
        p.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
            && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    })
}

pub fn resolve(r: &LocalRouting, id: &str, apps: &[AppEntry]) -> Result<LocalRouting, &'static str> {
    let index = family_reports::catalog_entries(id, apps);
    Ok(LocalRouting {
        mode: r.mode,
        apps: r.apps.iter().map(|id| index.get(id).map(|app| app.key.clone()).ok_or("Unknown application"))
            .collect::<Result<_, _>>()?,
    })
}

/// Windows can combine two local lists. A coordinator command intentionally switches
/// to the Android one-list semantics without deleting the user's local rules.
pub fn snapshot(state: &State, apps: &[AppEntry]) -> (Mode, Vec<String>) {
    if let Some(r) = &state.family_control.routing {
        return (r.mode, r.apps.iter().map(|key| family_reports::catalog_id(&state.family_control.id, key)).collect());
    }
    if !state.settings.split_enabled {
        return (Mode::All, Vec::new());
    }
    let include = state.lists.default_target == "direct";
    let rules = if include { &state.lists.white_apps } else { &state.lists.black_apps };
    let selected = crate::model::lines(rules).into_iter().filter_map(|rule| {
        apps.iter().find(|app| app.key.eq_ignore_ascii_case(&rule))
            .map(|app| family_reports::catalog_id(&state.family_control.id, &app.key))
    }).collect::<BTreeSet<_>>().into_iter().collect::<Vec<_>>();
    if selected.is_empty() { (Mode::All, selected) }
    else { (if include { Mode::Include } else { Mode::Exclude }, selected) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn only_own_policy_and_exact_valid_shape() {
        let id = "00112233aa";
        assert!(read(&json!({"devicePolicies":{"11112233aa":{"rev":4,"enabled":false}}}), id).unwrap().is_none());
        for v in [json!({"rev":0,"enabled":true}),json!({"rev":1,"enabled":null}),
            json!({"rev":1,"enabled":true,"other":3}),json!({"rev":1,"routing":{"mode":"all","apps":["com.test"]}}),
            json!({"rev":1,"routing":{"mode":"exclude","apps":["com.test","com.test"]}}),
            json!({"rev":1,"routing":{"mode":"exclude","apps":["C:\\tool.exe"]}})] {
            let input = json!({"devicePolicies":{(id):v}});
            assert!(read(&input, id).is_err());
        }
        assert_eq!(read(&json!({"devicePolicies":{(id):{"rev":4,"enabled":false}}}),id)
            .unwrap().unwrap().enabled, Some(false));
    }
    #[test]
    fn resolve_only_discovered_rules() {
        let id = "00112233aa";
        let a = AppEntry { name: "Test".into(), key: "Test.exe".into(), path: String::new() };
        let r = LocalRouting {mode:Mode::Include,apps:vec![family_reports::catalog_id(id,&a.key)]};
        assert_eq!(resolve(&r,id,&[a]).unwrap().apps,["Test.exe"]);
        assert!(resolve(&r,id,&[]).is_err());
    }
}
