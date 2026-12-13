use serde::{Deserialize, Serialize};
use strum::VariantArray;

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    schemars::JsonSchema,
    strum::Display,
    VariantArray,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum Gap {
    None,
    Sliver,
    RealPiece,
    Most,
}

impl Gap {
    #[must_use]
    pub const fn worth_keeping(self) -> bool {
        matches!(self, Self::RealPiece | Self::Most)
    }

    const fn description(self) -> &'static str {
        match self {
            Self::None => {
                "No real difference, or one that only counts if you stretch a principle to cover it."
            }
            Self::Sliver => "A sliver of the biggest change.",
            Self::RealPiece => "A real piece of it.",
            Self::Most => "Most of it.",
        }
    }

    #[must_use]
    pub fn instructions() -> String {
        Self::VARIANTS
            .iter()
            .map(|gap| format!("- `{gap}`: {}", gap.description()))
            .collect::<Vec<_>>()
            .join("\n")
    }
}
