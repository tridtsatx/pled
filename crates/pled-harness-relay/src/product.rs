//! Which edition a request comes from: both editions use the same URLs and say who they are in
//! the `User-Agent` (`Pled-Harness/1.2.0 (...)`, `Pled-IDE/1.0.0 (...)`).

use axum::http::{HeaderMap, header};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Product {
    /// Everything that is not the IDE: Pled Harness, unknown clients, curl, wget, browsers.
    #[default]
    Harness,
    Ide,
}

impl Product {
    /// `Pled-IDE/...` is the IDE; anything else, empty included, is the harness.
    pub fn from_user_agent(agent: &str) -> Self {
        let name = agent.trim_start().split(['/', ' ']).next().unwrap_or("");
        if name.eq_ignore_ascii_case("Pled-IDE") {
            Self::Ide
        } else {
            Self::Harness
        }
    }

    pub fn from_headers(headers: &HeaderMap) -> Self {
        headers
            .get(header::USER_AGENT)
            .and_then(|v| v.to_str().ok())
            .map_or(Self::Harness, Self::from_user_agent)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Harness => "Pled Harness",
            Self::Ide => "Pled IDE",
        }
    }

    /// A stable index for per-product tables.
    pub const fn slot(self) -> usize {
        match self {
            Self::Harness => 0,
            Self::Ide => 1,
        }
    }

    /// The other edition (a download falls back to its directory).
    pub const fn other(self) -> Self {
        match self {
            Self::Harness => Self::Ide,
            Self::Ide => Self::Harness,
        }
    }
}

#[cfg(test)]
#[path = "product_tests.rs"]
mod product_tests;
