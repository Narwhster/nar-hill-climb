use core::fmt;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InvalidIdentifier {
    #[error("`{field}` cannot be empty")]
    Empty { field: &'static str },
    #[error("Invalid `{field}`. Use the ID exactly as returned by the tool.")]
    InvalidId { field: &'static str },
}

fn local_id(value: &str, field: &'static str) -> Result<(), InvalidIdentifier> {
    if value
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        Ok(())
    } else {
        Err(InvalidIdentifier::InvalidId { field })
    }
}

macro_rules! identifier {
    ($name:ident, $label:literal, $prefix:literal, $digits:literal $(, $validate:ident)?) => {
        #[derive(
            Debug,
            Clone,
            PartialEq,
            Eq,
            PartialOrd,
            Ord,
            Hash,
            Serialize,
            Deserialize,
            schemars::JsonSchema,
        )]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);

        impl $name {
            pub fn parse(raw: impl Into<String>) -> Result<Self, InvalidIdentifier> {
                let value = raw.into().trim().to_owned();
                if value.is_empty() {
                    return Err(InvalidIdentifier::Empty { field: $label });
                }
                $($validate(&value, $label)?;)?
                Ok(Self(value))
            }

            #[must_use]
            pub fn from_seed(value: u128) -> Self {
                Self::from_hex_suffix($prefix, value, $digits)
            }

            fn from_hex_suffix(prefix: &str, value: u128, hex_digits: usize) -> Self {
                let width = hex_digits.clamp(1, 32);
                let full = format!("{value:032x}");
                let suffix = full.get(..width).unwrap_or(full.as_str());
                Self(format!("{}{suffix}", prefix.trim()))
            }

            #[must_use]
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl core::str::FromStr for $name {
            type Err = InvalidIdentifier;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                Self::parse(s)
            }
        }

        impl TryFrom<String> for $name {
            type Error = InvalidIdentifier;

            fn try_from(value: String) -> Result<Self, Self::Error> {
                Self::parse(value)
            }
        }

        impl From<$name> for String {
            fn from(value: $name) -> Self {
                value.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

identifier!(ClimbId, "climb_id", "climb-", 8, local_id);
identifier!(StepToken, "step_token", "", 32, local_id);
identifier!(CommitId, "commit_id", "", 8);
identifier!(ThreadId, "thread_id", "thread-", 8);
identifier!(FamilyName, "family", "family-", 4);
identifier!(BookmarkName, "bookmark", "hill-climb/", 8);
identifier!(WorkspaceName, "workspace_name", "nhc-", 10, local_id);
identifier!(EnvironmentId, "environment_id", "env-", 8);
identifier!(ProjectId, "project_id", "proj-", 8);
identifier!(ProviderInstanceId, "providerInstanceId", "provider-", 8);
identifier!(ModelId, "model", "model-", 8);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct UnixTimestamp(i64);

impl UnixTimestamp {
    #[must_use]
    pub const fn from_unix_secs(secs: i64) -> Self {
        Self(secs)
    }

    #[must_use]
    pub const fn as_unix_secs(self) -> i64 {
        self.0
    }

    #[must_use]
    pub const fn saturating_add_secs(self, secs: i64) -> Self {
        Self(self.0.saturating_add(secs))
    }

    #[must_use]
    pub fn saturating_add_minutes(self, minutes: u64) -> Self {
        let secs = i64::try_from(minutes.saturating_mul(60)).unwrap_or(i64::MAX);
        self.saturating_add_secs(secs)
    }

    #[must_use]
    pub const fn saturating_secs_since(self, earlier: Self) -> i64 {
        self.0.saturating_sub(earlier.0)
    }
}
