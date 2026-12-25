use crate::types::{Group, Host, Settings};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct SettingSource {
    pub setting: String,
    /// Group the value came from; `None` means the host itself.
    pub group_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct Effective {
    pub settings: Settings,
    pub sources: Vec<SettingSource>,
}

/// Settings that only make sense together. The nearest level that sets any of them supplies all
/// of them, so a host's own username is never combined with a group's unrelated key.
const TOGETHER: &[&[&str]] = &[
    &["identity_id", "username", "password", "key_id"],
    &["proxy_kind", "proxy_host", "proxy_port", "proxy_username", "proxy_password"],
    &["telnet_username", "telnet_password"],
    &["startup_snippet_id", "startup_command"],
];

fn as_map(s: &Settings) -> Map<String, Value> {
    let Ok(Value::Object(m)) = serde_json::to_value(s) else { unreachable!("Settings is a struct") };
    m.into_iter().filter(|(_, v)| !v.is_null()).collect()
}

/// Works out the settings a host really uses: its own, then its group's, then the parents'.
pub fn resolve(host: &Host, groups: &BTreeMap<String, Group>) -> Effective {
    let mut merged = as_map(&host.settings);
    let mut sources: Vec<_> =
        merged.keys().map(|k| SettingSource { setting: k.clone(), group_id: None }).collect();
    let mut seen = HashSet::new();
    let mut next = host.group_id.clone();
    // Two devices moving groups at the same time can create a loop; stop when one repeats.
    while let Some(id) = next.take().filter(|id| seen.insert(id.clone())) {
        let Some(group) = groups.get(&id) else { break };
        let level = as_map(&group.settings);
        let taken: HashSet<&str> = TOGETHER
            .iter()
            .filter(|set| set.iter().any(|k| merged.contains_key(*k)))
            .flat_map(|set| set.iter().copied())
            .collect();
        let new: Vec<_> = level
            .into_iter()
            .filter(|(k, _)| !merged.contains_key(k) && !taken.contains(k.as_str()))
            .collect();
        for (k, v) in new {
            sources.push(SettingSource { setting: k.clone(), group_id: Some(id.clone()) });
            merged.insert(k, v);
        }
        next = group.parent_id.clone();
    }
    let settings = serde_json::from_value(Value::Object(merged)).expect("came from Settings");
    Effective { settings, sources }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(parent: Option<&str>, settings: Settings) -> Group {
        Group { parent_id: parent.map(Into::into), settings, ..Default::default() }
    }

    #[test]
    fn nearest_value_wins_per_setting() {
        let groups = BTreeMap::from([
            ("root".into(), group(None, Settings { port: Some(1), theme_id: Some("red".into()), ..Default::default() })),
            ("prod".into(), group(Some("root"), Settings { port: Some(2), ..Default::default() })),
        ]);
        let host = Host { group_id: Some("prod".into()), ..Default::default() };
        let e = resolve(&host, &groups);
        assert_eq!((e.settings.port, e.settings.theme_id.as_deref()), (Some(2), Some("red")));
        assert!(e.sources.contains(&SettingSource { setting: "theme_id".into(), group_id: Some("root".into()) }));
    }

    #[test]
    fn credentials_are_not_mixed_between_levels() {
        let g = Settings { username: Some("root".into()), key_id: Some("k".into()), ..Default::default() };
        let groups = BTreeMap::from([("g".into(), group(None, g))]);
        let mut host = Host { group_id: Some("g".into()), ..Default::default() };
        host.settings.username = Some("deploy".into());
        let e = resolve(&host, &groups).settings;
        assert_eq!((e.username.as_deref(), e.key_id), (Some("deploy"), None));
    }

    #[test]
    fn group_loops_terminate() {
        let groups = BTreeMap::from([
            ("a".into(), group(Some("b"), Settings::default())),
            ("b".into(), group(Some("a"), Settings { port: Some(9), ..Default::default() })),
        ]);
        let host = Host { group_id: Some("a".into()), ..Default::default() };
        assert_eq!(resolve(&host, &groups).settings.port, Some(9));
    }
}
