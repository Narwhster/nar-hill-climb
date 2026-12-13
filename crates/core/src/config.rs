use core::num::{NonZeroU64, NonZeroUsize};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::error::SettingsError;
use crate::id::{BookmarkName, FamilyName, ModelId, ProviderInstanceId};
use crate::nonempty::NonEmpty;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "f64", into = "f64")]
pub struct UnitInterval(f64);

// Construction rejects NaN, so equality is reflexive.
impl Eq for UnitInterval {}

impl UnitInterval {
    #[must_use]
    pub fn percentage(self) -> String {
        let value = format!("{:.8}", self.0 * 100.0);
        format!("{}%", value.trim_end_matches('0').trim_end_matches('.'))
    }

    #[must_use]
    pub const fn get(self) -> f64 {
        self.0
    }
}

impl TryFrom<f64> for UnitInterval {
    type Error = SettingsError;

    fn try_from(value: f64) -> Result<Self, Self::Error> {
        if !(0.0..=1.0).contains(&value) {
            return Err(SettingsError::InvalidUnitInterval { value });
        }
        Ok(Self(value))
    }
}

impl From<UnitInterval> for f64 {
    fn from(value: UnitInterval) -> Self {
        value.0
    }
}

#[derive(schemars::JsonSchema, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ModelOptionValue {
    String(String),
    Bool(bool),
}

#[derive(schemars::JsonSchema, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schemars(rename = "Model")]
pub struct AgentTarget {
    /// Provider ID from T3 Code’s `orchestrator_capabilities`.
    #[schemars(with = "String")]
    pub provider_instance_id: ProviderInstanceId,
    /// Model ID for this provider.
    #[schemars(with = "String")]
    pub model: ModelId,
    /// Short name for use in rotation. Defaults to the model ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub name: Option<ModelId>,
    /// Provider options, such as reasoningEffort.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub options: BTreeMap<String, ModelOptionValue>,
    /// For automatic pairing. Defaults to the provider.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub family: Option<FamilyName>,
}

impl AgentTarget {
    #[must_use]
    pub fn name(&self) -> &ModelId {
        self.name.as_ref().unwrap_or(&self.model)
    }

    #[must_use]
    pub fn label(&self) -> String {
        self.name().to_string()
    }

    fn family(&self) -> &str {
        self.family
            .as_ref()
            .map_or(self.provider_instance_id.as_str(), FamilyName::as_str)
    }
}

#[derive(schemars::JsonSchema, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "Round")]
pub struct RoundPlan {
    /// One independent climber per name, including repeats.
    #[schemars(with = "Vec<String>", length(min = 1))]
    pub climbers: Vec<ModelId>,
    /// One independent vote per name on every eligible change.
    #[schemars(with = "Vec<String>", length(min = 1))]
    pub comparers: Vec<ModelId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Round {
    pub climbers: NonEmpty<AgentTarget>,
    pub comparers: NonEmpty<AgentTarget>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Rotation(NonEmpty<Round>);

impl Rotation {
    pub fn resolve(
        models: &[AgentTarget],
        plan: Option<&[RoundPlan]>,
    ) -> Result<Self, SettingsError> {
        if models.is_empty() {
            return Err(SettingsError::NoModels);
        }
        let mut names = BTreeMap::new();
        for model in models {
            if names.insert(model.name(), model).is_some() {
                return Err(SettingsError::DuplicateName {
                    name: model.name().clone(),
                });
            }
        }
        let Some(plan) = plan else {
            return Self::automatic(models);
        };
        let mut rounds = Vec::new();
        for (index, entry) in plan.iter().enumerate() {
            let round = index + 1;
            let resolve = |participants: &[ModelId], role| {
                let targets = participants
                    .iter()
                    .map(|name| {
                        names.get(name).copied().cloned().ok_or_else(|| {
                            SettingsError::UnknownModel {
                                round,
                                role,
                                name: name.clone(),
                                available: names
                                    .keys()
                                    .map(ToString::to_string)
                                    .collect::<Vec<_>>()
                                    .join(", "),
                            }
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                NonEmpty::try_from(targets).map_err(|_| SettingsError::EmptyRole { round, role })
            };
            rounds.push(Round {
                climbers: resolve(&entry.climbers, "climbers")?,
                comparers: resolve(&entry.comparers, "comparers")?,
            });
        }
        Ok(Self(
            NonEmpty::try_from(rounds).map_err(|_| SettingsError::EmptyRotation)?,
        ))
    }

    fn automatic(models: &[AgentTarget]) -> Result<Self, SettingsError> {
        let rounds = models
            .iter()
            .enumerate()
            .map(|(i, climber)| {
                let mut next = models.iter().cycle().skip(i + 1).take(models.len());
                let comparer = next
                    .clone()
                    .find(|model| model.family() != climber.family())
                    .or_else(|| next.next())
                    .unwrap_or(climber);
                Round {
                    climbers: NonEmpty::from_one(climber.clone()),
                    comparers: NonEmpty::from_one(comparer.clone()),
                }
            })
            .collect::<Vec<_>>();
        Ok(Self(
            NonEmpty::try_from(rounds).map_err(|_| SettingsError::NoModels)?,
        ))
    }

    #[must_use]
    pub fn at(&self, round_number: usize) -> &Round {
        self.0.get_wrapping(round_number.saturating_sub(1))
    }

    pub fn rounds(&self) -> impl Iterator<Item = &Round> {
        self.0.iter()
    }
}

impl Round {
    #[must_use]
    pub fn names(&self) -> (String, String) {
        let labels = |models: &NonEmpty<AgentTarget>| {
            models
                .iter()
                .map(AgentTarget::label)
                .collect::<Vec<_>>()
                .join(", ")
        };
        (labels(&self.climbers), labels(&self.comparers))
    }

    #[must_use]
    pub fn plan(&self) -> RoundPlan {
        let names =
            |models: &NonEmpty<AgentTarget>| models.iter().map(|m| m.name().clone()).collect();
        RoundPlan {
            climbers: names(&self.climbers),
            comparers: names(&self.comparers),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StopPolicy {
    pub min_pass_ratio: UnitInterval,
    pub max_rounds: Option<NonZeroUsize>,
}

impl Default for StopPolicy {
    fn default() -> Self {
        Self {
            min_pass_ratio: UnitInterval(0.5),
            max_rounds: NonZeroUsize::new(5),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClimbSettings {
    pub repo_path: String,
    pub target_path: Option<String>,
    pub principle_paths: NonEmpty<String>,
    pub bookmark: BookmarkName,
    pub rotation: Rotation,
    pub stop_policy: StopPolicy,
    pub max_concurrency: NonZeroUsize,
    pub inactivity_timeout_minutes: Option<NonZeroU64>,
}
