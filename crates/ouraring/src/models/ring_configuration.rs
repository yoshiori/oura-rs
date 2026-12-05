use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Ring configuration. (Oura schema `PublicRingConfiguration`, endpoint
/// `ring_configuration`.)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct RingConfiguration {
    /// Unique identifier of the object.
    pub id: String,
    /// Color of the ring.
    pub color: Option<RingColor>,
    /// Design of the ring.
    pub design: Option<RingDesign>,
    /// Firmware version of the ring.
    pub firmware_version: Option<String>,
    /// Hardware type of the ring.
    pub hardware_type: Option<RingHardwareType>,
    /// UTC timestamp indicating when the ring was set up.
    pub set_up_at: Option<Timestamp>,
    /// US size of the ring.
    pub size: Option<i64>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

string_enum! {
    /// Possible ring colors. (Oura schema `PublicRingColor`.)
    pub enum RingColor {
        /// `brushed_silver`
        BrushedSilver = "brushed_silver",
        /// `glossy_black`
        GlossyBlack = "glossy_black",
        /// `glossy_gold`
        GlossyGold = "glossy_gold",
        /// `glossy_white`
        GlossyWhite = "glossy_white",
        /// `gucci`
        Gucci = "gucci",
        /// `matt_gold`
        MattGold = "matt_gold",
        /// `rose`
        Rose = "rose",
        /// `silver`
        Silver = "silver",
        /// `stealth_black`
        StealthBlack = "stealth_black",
        /// `titanium`
        Titanium = "titanium",
        /// `titanium_and_gold`
        TitaniumAndGold = "titanium_and_gold",
        /// `cloud`
        Cloud = "cloud",
        /// `petal`
        Petal = "petal",
        /// `midnight`
        Midnight = "midnight",
        /// `tide`
        Tide = "tide",
        /// `deep_rose`
        DeepRose = "deep_rose",
    }
}

string_enum! {
    /// Possible ring designs. (Oura schema `PublicRingDesign`.)
    pub enum RingDesign {
        /// `heritage`
        Heritage = "heritage",
        /// `balance`
        Balance = "balance",
        /// `balance_diamond`
        BalanceDiamond = "balance_diamond",
        /// `horizon`
        Horizon = "horizon",
        /// `ceramic`
        Ceramic = "ceramic",
    }
}

string_enum! {
    /// Possible ring hardware types. (Oura schema `PublicRingHardwareType`.)
    pub enum RingHardwareType {
        /// `gen1`
        Gen1 = "gen1",
        /// `gen2`
        Gen2 = "gen2",
        /// `gen2m`
        Gen2m = "gen2m",
        /// `gen3`
        Gen3 = "gen3",
        /// `gen4`
        Gen4 = "gen4",
        /// `or5`
        Or5 = "or5",
    }
}

impl_extra!(RingConfiguration);
record!(RingConfiguration, "ring_configuration");
