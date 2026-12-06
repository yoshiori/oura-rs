use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Daily SpO2 (Oxygen saturation). (Oura schema `PublicDailySpO2`, endpoint
/// `daily_spo2`.)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct DailySpo2 {
    /// Unique identifier of the object.
    pub id: String,
    /// Breathing Disturbance Index (BDI) calculated using detected SpO2 drops
    /// from timeseries. Values should be in range [0, 100]
    pub breathing_disturbance_index: Option<i64>,
    /// Day that the spo2 values belong to.
    pub day: Date,
    /// The daily SpO2 percentage value aggregates. Sourced from SpO2
    /// percentage timeseries values.
    pub spo2_percentage: Option<Spo2AggregatedValues>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

/// Object defining public spo2 aggregated values. (Oura schema
/// `PublicSpo2AggregatedValues`.)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Spo2AggregatedValues {
    /// Average of spo2.
    pub average: f64,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

impl_extra!(DailySpo2, Spo2AggregatedValues);
document!(DailySpo2, "daily_spo2", day);
