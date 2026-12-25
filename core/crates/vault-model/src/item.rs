use crate::types::Kind;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use web_time::{SystemTime, UNIX_EPOCH};

/// Hybrid logical clock reading. Ordered by time, then counter, then device, so any two stamps
/// are comparable the same way on every device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Stamp(pub u64, pub u32, pub u64);

/// Issues stamps that never go backwards, even if the system clock does or another device's clock
/// runs ahead.
#[derive(Debug, Clone)]
pub struct Clock {
    last: Stamp,
    device: u64,
}

impl Clock {
    pub fn new(device: u64, last: Stamp) -> Self {
        Self { last, device }
    }
    pub fn now(&mut self) -> Stamp {
        let ms = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
        self.at(ms)
    }
    pub fn at(&mut self, ms: u64) -> Stamp {
        self.last = if ms > self.last.0 {
            Stamp(ms, 0, self.device)
        } else {
            Stamp(self.last.0, self.last.1 + 1, self.device)
        };
        self.last
    }
    /// Later local edits must win over everything already seen.
    pub fn observe(&mut self, s: Stamp) {
        if s > self.last {
            self.last = s;
        }
    }
    pub fn last(&self) -> Stamp {
        self.last
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Field {
    v: Value,
    t: Stamp,
}

/// Merge takes the newest value of each field: commutative, associative and idempotent, so devices
/// converge in any order and a replayed old copy never undoes anything.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub kind: Kind,
    fields: BTreeMap<String, Field>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    deleted: Option<Stamp>,
}

impl Item {
    pub fn new(kind: Kind) -> Self {
        Self { kind, fields: BTreeMap::new(), deleted: None }
    }

    /// Applies an edit. Only fields that really changed are stamped, so two devices editing
    /// different fields of one host keep both edits. Returns false if nothing changed.
    pub fn edit(&mut self, values: Map<String, Value>, clock: &mut Clock) -> bool {
        let revive = self.is_deleted();
        let changed: Vec<_> = values
            .into_iter()
            .filter(|(k, v)| match self.fields.get(k) {
                Some(f) => f.v != *v,
                None => !v.is_null(),
            })
            .collect();
        if changed.is_empty() && !revive {
            return false;
        }
        let t = clock.now();
        if changed.is_empty() {
            // Undelete without other edits: touch any field so it outranks the deletion.
            if let Some(f) = self.fields.values_mut().next() {
                f.t = t;
            }
        }
        for (k, v) in changed {
            self.fields.insert(k, Field { v, t });
        }
        true
    }

    pub fn delete(&mut self, clock: &mut Clock) {
        self.deleted = Some(clock.now());
        // A tombstone needs no content; dropping it also removes the secrets.
        self.fields.clear();
    }

    pub fn is_deleted(&self) -> bool {
        self.deleted.is_some_and(|d| self.fields.values().all(|f| f.t < d))
    }

    pub fn merge(&mut self, other: &Item) {
        for (k, theirs) in &other.fields {
            match self.fields.get_mut(k) {
                Some(ours) if (ours.t, rank(&ours.v)) >= (theirs.t, rank(&theirs.v)) => {}
                Some(ours) => *ours = theirs.clone(),
                None => {
                    self.fields.insert(k.clone(), theirs.clone());
                }
            }
        }
        self.deleted = self.deleted.max(other.deleted);
        if let Some(d) = self.deleted {
            // An edit made after the deletion keeps the item, with the fields edited since.
            self.fields.retain(|_, f| f.t >= d);
        }
    }

    pub fn latest_stamp(&self) -> Stamp {
        self.fields.values().map(|f| f.t).chain(self.deleted).max().unwrap_or_default()
    }

    pub fn values(&self) -> Map<String, Value> {
        self.fields.iter().filter(|(_, f)| !f.v.is_null()).map(|(k, f)| (k.clone(), f.v.clone())).collect()
    }

    pub fn get(&self, field: &str) -> Option<&Value> {
        self.fields.get(field).map(|f| &f.v).filter(|v| !v.is_null())
    }

    /// Copy without the given fields. Leaving a field out means "no information", not "cleared".
    pub fn without(&self, fields: &[&str]) -> Item {
        let mut i = self.clone();
        i.fields.retain(|k, _| !fields.contains(&k.as_str()));
        i
    }

    pub fn fork(&self, clock: &mut Clock) -> Item {
        let t = clock.now();
        let mut i = self.clone();
        i.fields.values_mut().for_each(|f| f.t = t);
        i.deleted = None;
        i
    }
}

/// Deterministic tie-break for equal stamps, which only a corrupted or hostile copy produces.
fn rank(v: &Value) -> String {
    v.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use serde_json::json;

    fn map(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn edits_to_different_fields_both_survive() {
        let (mut ca, mut cb) = (Clock::new(1, Stamp::default()), Clock::new(2, Stamp::default()));
        let mut a = Item::new(Kind::Host);
        a.edit(map(json!({"label": "web", "port": 22})), &mut ca);
        let mut b = a.clone();
        cb.observe(a.latest_stamp());
        a.edit(map(json!({"label": "web-1", "port": 22})), &mut ca);
        b.edit(map(json!({"label": "web", "port": 2222})), &mut cb);
        let mut m = a.clone();
        m.merge(&b);
        assert_eq!(Value::Object(m.values()), json!({"label": "web-1", "port": 2222}));
        b.merge(&a);
        assert_eq!(b, m);
    }

    #[test]
    fn clock_ahead_on_another_device_does_not_win_forever() {
        let mut ahead = Clock::new(1, Stamp::default());
        let mut a = Item::new(Kind::Host);
        ahead.at(u64::MAX / 2);
        a.edit(map(json!({"label": "future"})), &mut ahead);
        let mut ours = Clock::new(2, Stamp::default());
        ours.observe(a.latest_stamp());
        let mut b = a.clone();
        assert!(b.edit(map(json!({"label": "mine"})), &mut ours));
        b.merge(&a);
        assert_eq!(b.get("label"), Some(&json!("mine")));
    }

    #[test]
    fn delete_beats_older_edits_and_loses_to_newer_ones() {
        let mut c = Clock::new(1, Stamp::default());
        let mut a = Item::new(Kind::Host);
        a.edit(map(json!({"label": "x", "password": "p"})), &mut c);
        let old = a.clone();
        a.delete(&mut c);
        assert!(a.is_deleted() && a.values().is_empty());
        a.merge(&old);
        assert!(a.is_deleted(), "a replayed old copy must not bring it back");
        let mut newer = old.clone();
        newer.edit(map(json!({"label": "y"})), &mut c);
        a.merge(&newer);
        assert!(!a.is_deleted());
        assert_eq!(a.get("label"), Some(&json!("y")));
    }

    #[test]
    fn unknown_fields_from_newer_versions_are_kept() {
        let mut c = Clock::new(1, Stamp::default());
        let mut a = Item::new(Kind::Host);
        a.edit(map(json!({"label": "x", "from_the_future": [1, 2]})), &mut c);
        a.edit(map(json!({"label": "y"})), &mut c);
        assert_eq!(a.get("from_the_future"), Some(&json!([1, 2])));
    }

    fn arb_item() -> impl Strategy<Value = Item> {
        let field = ("[a-c]", 0..4u64, (0..4u64, 0..2u32, 0..3u64));
        (proptest::collection::vec(field, 0..5), proptest::option::of((0..4u64, 0..2u32, 0..3u64))).prop_map(
            |(fs, d)| {
                let deleted = d.map(|d| Stamp(d.0, d.1, d.2));
                let mut fields: BTreeMap<_, _> = fs
                    .into_iter()
                    .map(|(k, v, t)| (k, Field { v: json!(v), t: Stamp(t.0, t.1, t.2) }))
                    .collect();
                if let Some(d) = deleted {
                    fields.retain(|_, f| f.t >= d);
                }
                Item { kind: Kind::Host, fields, deleted }
            },
        )
    }

    proptest! {
        #[test]
        fn merge_order_does_not_matter(a in arb_item(), b in arb_item(), c in arb_item()) {
            let m = |x: &Item, y: &Item| { let mut r = x.clone(); r.merge(y); r };
            prop_assert_eq!(m(&a, &b), m(&b, &a));
            prop_assert_eq!(m(&m(&a, &b), &c), m(&a, &m(&b, &c)));
            prop_assert_eq!(m(&a, &a), a);
        }
    }
}
