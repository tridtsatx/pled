//! UI frame cadence, including named and numeric update rates.

use std::time::Duration;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ups {
    Fixed(u16),
    Dynamic,
    Auto,
}

impl Default for Ups {
    fn default() -> Self {
        Self::Fixed(10)
    }
}

impl Ups {
    pub fn frame_interval(&self, detected_hz: Option<u16>) -> Option<Duration> {
        match *self {
            Self::Dynamic => None,
            Self::Fixed(n) => {
                let clamped = n.clamp(1, 240);
                Some(Duration::from_millis(1000 / clamped as u64))
            }
            Self::Auto => {
                let hz = detected_hz.unwrap_or(10);
                let clamped = hz.clamp(1, 240);
                Some(Duration::from_millis(1000 / clamped as u64))
            }
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum UpsHelper {
    Fixed(u16),
    Named(UpsNamed),
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum UpsNamed {
    Dynamic,
    Auto,
}

impl Serialize for Ups {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        let helper = match *self {
            Self::Fixed(n) => UpsHelper::Fixed(n),
            Self::Dynamic => UpsHelper::Named(UpsNamed::Dynamic),
            Self::Auto => UpsHelper::Named(UpsNamed::Auto),
        };
        helper.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Ups {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let helper = UpsHelper::deserialize(deserializer)?;
        let ups = match helper {
            UpsHelper::Fixed(n) => Self::Fixed(n),
            UpsHelper::Named(UpsNamed::Dynamic) => Self::Dynamic,
            UpsHelper::Named(UpsNamed::Auto) => Self::Auto,
        };
        Ok(ups)
    }
}
