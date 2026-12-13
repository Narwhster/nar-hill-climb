use std::time::{SystemTime, UNIX_EPOCH};

use nar_hill_climb_core::UnixTimestamp;

#[must_use]
pub fn now() -> UnixTimestamp {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    UnixTimestamp::from_unix_secs(secs)
}
