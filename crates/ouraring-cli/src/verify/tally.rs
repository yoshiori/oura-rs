//! Accumulates what one endpoint's documents showed, then turns it into
//! that endpoint's findings. Only the sample document used to ask the model
//! which fields it requires holds response values, and it never leaves this
//! module.

use std::collections::BTreeMap;

use serde_json::Value;

use super::decode::Category;
use super::model::Model;
use super::report::{DecodeFailure, FieldModel, FieldReport, Findings, UnknownEnum, UnknownField};
use super::safe::{EnumValue, JsonType, SafePath};

#[derive(Debug, Default)]
struct FieldStats {
    /// Present with a value other than `null`.
    present: u64,
    null: u64,
    types: BTreeMap<JsonType, u64>,
}

/// The documents of one endpoint, seen one at a time.
pub struct Tally {
    model: Model,
    documents: u64,
    decoded: u64,
    failures: BTreeMap<(SafePath, Category), u64>,
    extras: BTreeMap<SafePath, BTreeMap<JsonType, u64>>,
    enums: BTreeMap<(SafePath, &'static str, EnumValue), u64>,
    /// How many objects were seen at each path.
    objects: BTreeMap<SafePath, u64>,
    fields: BTreeMap<SafePath, FieldStats>,
    /// The number type the model gives each path.
    model_numbers: BTreeMap<SafePath, JsonType>,
    /// The first document that decoded, to ask the model about fields.
    sample: Option<Value>,
}

impl Tally {
    pub fn new(model: Model) -> Self {
        Self {
            model,
            documents: 0,
            decoded: 0,
            failures: BTreeMap::new(),
            extras: BTreeMap::new(),
            enums: BTreeMap::new(),
            objects: BTreeMap::new(),
            fields: BTreeMap::new(),
            model_numbers: BTreeMap::new(),
            sample: None,
        }
    }

    pub fn add(&mut self, raw: &Value) {
        self.documents += 1;
        self.shape(raw, &SafePath::root());
        match (self.model.check)(raw) {
            Ok(decoded) => {
                self.decoded += 1;
                for (path, json_type) in decoded.unrecognized.extras {
                    *self
                        .extras
                        .entry(path)
                        .or_default()
                        .entry(json_type)
                        .or_default() += 1;
                }
                for key in decoded.unrecognized.enums {
                    *self.enums.entry(key).or_default() += 1;
                }
                for (path, kind) in decoded.numbers {
                    self.model_numbers.entry(path).or_insert(kind);
                }
                if self.sample.is_none() {
                    self.sample = Some(raw.clone());
                }
            }
            Err(failure) => {
                *self
                    .failures
                    .entry((failure.path, failure.category))
                    .or_default() += 1;
            }
        }
    }

    fn shape(&mut self, value: &Value, at: &SafePath) {
        match value {
            Value::Object(map) => {
                *self.objects.entry(at.clone()).or_default() += 1;
                for (key, child) in map {
                    let path = at.key(key);
                    self.count(&path, child);
                    self.shape(child, &path);
                }
            }
            Value::Array(items) => {
                let path = at.element();
                for child in items {
                    self.count(&path, child);
                    self.shape(child, &path);
                }
            }
            _ => {}
        }
    }

    fn count(&mut self, path: &SafePath, value: &Value) {
        let stats = self.fields.entry(path.clone()).or_default();
        if value.is_null() {
            stats.null += 1;
        } else {
            stats.present += 1;
        }
        *stats.types.entry(JsonType::of(value)).or_default() += 1;
    }

    pub fn finish(self) -> Findings {
        let extra_paths: Vec<&SafePath> = self.extras.keys().collect();
        let under_extra = |path: &SafePath| extra_paths.iter().any(|e| path.starts_with(e));
        let fields = self
            .fields
            .iter()
            .map(|(path, stats)| {
                let absent = (!path.is_element()).then(|| {
                    let parents = path
                        .parent()
                        .and_then(|parent| self.objects.get(&parent).copied())
                        .unwrap_or(0);
                    parents.saturating_sub(stats.present + stats.null)
                });
                let always_set = absent == Some(0) && stats.null == 0;
                let in_model = !under_extra(path);
                FieldReport {
                    path: path.clone(),
                    in_model,
                    present: stats.present,
                    null: stats.null,
                    absent,
                    types: stats.types.clone(),
                    model: FieldModel {
                        number: self.model_numbers.get(path).copied(),
                        // Only asked where it matters: a field the response
                        // always sets, which the model may not require.
                        accepts_absent: (in_model && always_set)
                            .then(|| self.accepts(path, Edit::Remove))
                            .flatten(),
                        accepts_null: (in_model && always_set)
                            .then(|| self.accepts(path, Edit::Null))
                            .flatten(),
                    },
                }
            })
            .collect();
        Findings {
            documents: self.documents,
            decoded: self.decoded,
            decode_failures: self
                .failures
                .into_iter()
                .map(|((path, category), count)| DecodeFailure {
                    path,
                    category,
                    count,
                })
                .collect(),
            unknown_fields: self
                .extras
                .into_iter()
                .map(|(path, types)| UnknownField {
                    count: types.values().sum(),
                    path,
                    types,
                })
                .collect(),
            known_fields: Vec::new(),
            unknown_enum_values: self
                .enums
                .into_iter()
                .map(|((path, enum_type, value), count)| UnknownEnum {
                    path,
                    enum_type,
                    value,
                    count,
                })
                .collect(),
            fields,
        }
    }

    /// Whether the model still decodes the sample with the field at `path`
    /// removed or set to `null`; `None` when that cannot be asked (no
    /// sample, or a path through an array or an odd key).
    fn accepts(&self, path: &SafePath, edit: Edit) -> Option<bool> {
        let mut sample = self.sample.clone()?;
        let keys = path.keys()?;
        let (last, parents) = keys.split_last()?;
        let mut node = &mut sample;
        for key in parents {
            node = node.get_mut(*key)?;
        }
        let object = node.as_object_mut()?;
        match edit {
            Edit::Remove => {
                object.remove(*last)?;
            }
            Edit::Null => {
                *object.get_mut(*last)? = Value::Null;
            }
        }
        Some((self.model.check)(&sample).is_ok())
    }
}

#[derive(Clone, Copy)]
enum Edit {
    Remove,
    Null,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::verify::model::for_endpoint;
    use serde_json::json;

    fn tally(endpoint: &str, documents: &[Value]) -> Findings {
        let mut tally = Tally::new(for_endpoint(endpoint).unwrap());
        for document in documents {
            tally.add(document);
        }
        tally.finish()
    }

    fn field<'a>(findings: &'a Findings, path: &str) -> &'a FieldReport {
        findings
            .fields
            .iter()
            .find(|f| f.path.to_string() == path)
            .unwrap_or_else(|| panic!("no field {path}"))
    }

    #[test]
    fn presence_counts_and_model_requirements() {
        let documents = [
            json!({"bpm": 60, "source": "rest", "timestamp": "2026-11-01T00:00:00Z", "timestamp_unix": 1, "producer_timestamp": null}),
            json!({"bpm": 61, "source": "rest", "timestamp": "2026-11-01T00:05:00Z", "timestamp_unix": 2, "producer_timestamp": null}),
        ];
        let findings = tally("heartrate", &documents);
        assert_eq!((findings.documents, findings.decoded), (2, 2));
        let unix = field(&findings, "timestamp_unix");
        assert_eq!((unix.present, unix.null, unix.absent), (2, 0, Some(0)));
        assert_eq!(unix.model.accepts_absent, Some(true));
        assert_eq!(unix.model.accepts_null, Some(true));
        assert_eq!(unix.model.number, Some(JsonType::Integer));
        let bpm = field(&findings, "bpm");
        assert_eq!(bpm.model.accepts_absent, Some(false));
        assert_eq!(bpm.model.accepts_null, Some(false));
        let producer = field(&findings, "producer_timestamp");
        assert!(!producer.in_model);
        assert_eq!((producer.present, producer.null), (0, 2));
        assert_eq!(producer.model.accepts_absent, None);
        assert_eq!(findings.unknown_fields.len(), 1);
        assert_eq!(
            findings.unknown_fields[0].path.to_string(),
            "producer_timestamp"
        );
        assert_eq!(findings.unknown_fields[0].count, 2);
    }

    #[test]
    fn absent_is_counted_against_the_parent_objects() {
        let documents = [
            json!({"bpm": 60, "source": "rest", "timestamp": "2026-11-01T00:00:00Z"}),
            json!({"bpm": 61, "source": "rest", "timestamp": "2026-11-01T00:05:00Z", "timestamp_unix": null}),
            json!({"bpm": 62, "source": "rest", "timestamp": "2026-11-01T00:10:00Z", "timestamp_unix": 3}),
        ];
        let findings = tally("heartrate", &documents);
        let unix = field(&findings, "timestamp_unix");
        assert_eq!((unix.present, unix.null, unix.absent), (1, 1, Some(1)));
        // Not always set, so the model is not asked.
        assert_eq!(unix.model.accepts_absent, None);
    }

    #[test]
    fn failures_are_grouped_by_path_and_category() {
        let good = json!({"bpm": 60, "source": "rest", "timestamp": "2026-11-01T00:00:00Z"});
        let mut bad = good.clone();
        bad["bpm"] = json!("CANARY");
        let findings = tally("heartrate", &[good, bad.clone(), bad]);
        assert_eq!((findings.documents, findings.decoded), (3, 1));
        assert_eq!(findings.decode_failures.len(), 1);
        assert_eq!(findings.decode_failures[0].count, 2);
        assert_eq!(findings.decode_failures[0].path.to_string(), "bpm");
        let bpm = field(&findings, "bpm");
        assert_eq!(bpm.types.get(&JsonType::String), Some(&2));
    }

    #[test]
    fn array_elements_have_no_absent_count() {
        let documents = [json!({
            "id": "a", "contributors": {}, "day": "2026-11-01",
            "timestamp": "2026-11-01T00:00:00+09:00",
            "active_calories": 1, "average_met_minutes": 1, "equivalent_walking_distance": 1,
            "high_activity_met_minutes": 1, "high_activity_time": 1, "inactivity_alerts": 1,
            "low_activity_met_minutes": 1, "low_activity_time": 1, "medium_activity_met_minutes": 1,
            "medium_activity_time": 1, "meters_to_target": 1, "non_wear_time": 1, "resting_time": 1,
            "sedentary_met_minutes": 1, "sedentary_time": 1, "steps": 1, "target_calories": 1,
            "target_meters": 1, "total_calories": 1,
            "met": {"interval": 60, "items": [1, 2, null], "timestamp": "2026-11-01T00:00:00+09:00"}
        })];
        let findings = tally("daily_activity", &documents);
        let items = field(&findings, "met.items[]");
        assert_eq!((items.present, items.null, items.absent), (2, 1, None));
        assert_eq!(items.model.number, Some(JsonType::Float));
        let interval = field(&findings, "met.interval");
        assert_eq!(interval.model.accepts_absent, Some(false));
        assert_eq!(
            field(&findings, "average_met_minutes").model.number,
            Some(JsonType::Float)
        );
    }
}
