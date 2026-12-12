//! `system.stats`: how busy the computer is, for plugins with the `system.stats` capability
//! (system monitors, status widgets). One sampler serves every plugin; samples taken closer
//! together than [`MIN_INTERVAL`] are answered from the last one, so many widgets polling at
//! once cost one reading.

use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use spellbar_platform::processes::{LoadSampler, NetworkSampler, NetworkThroughput, SystemLoad};

use super::lock;

/// The shortest time between two readings of the system.
pub(super) const MIN_INTERVAL: Duration = Duration::from_secs(1);

/// The shared sampler.
#[derive(Debug, Default)]
pub(super) struct SystemStats {
    inner: Mutex<Inner>,
}

#[derive(Debug, Default)]
struct Inner {
    load: LoadSampler,
    network: NetworkSampler,
    last: Option<(Instant, Value)>,
}

impl SystemStats {
    /// The latest reading as the SDK's `SystemStats` object.
    ///
    /// # Errors
    ///
    /// When neither CPU and memory nor the network can be read.
    pub fn sample(&self) -> Result<Value, String> {
        let mut inner = lock(&self.inner);
        if let Some((at, value)) = &inner.last
            && at.elapsed() < MIN_INTERVAL
        {
            return Ok(value.clone());
        }
        let load = inner.load.sample().ok();
        let network = inner.network.sample().ok();
        if load.is_none() && network.is_none() {
            return Err("the system load cannot be read here".into());
        }
        let value = to_json(load, network, SystemTime::now());
        inner.last = Some((Instant::now(), value.clone()));
        Ok(value)
    }
}

/// The SDK's `SystemStats`: a field is `null` where the system cannot be read.
fn to_json(load: Option<SystemLoad>, network: Option<NetworkThroughput>, now: SystemTime) -> Value {
    let timestamp = now.duration_since(UNIX_EPOCH).map_or(0, |since| {
        u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
    });
    json!({
        "timestamp": timestamp,
        "cpu": load.map(|load| json!({ "usage": round(f64::from(load.cpu)) })),
        "memory": load.map(|load| json!({ "used": load.memory_used, "total": load.memory_total })),
        "network": network.map(|network| json!({
            "receivedPerSecond": network.received_per_second.round(),
            "transmittedPerSecond": network.transmitted_per_second.round(),
            "receivedTotal": network.received_total,
            "transmittedTotal": network.transmitted_total,
        })),
    })
}

/// One decimal is all a chart can show.
fn round(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readings_become_the_sdk_shape() {
        let value = to_json(
            Some(SystemLoad {
                cpu: 12.345,
                memory_used: 4,
                memory_total: 16,
            }),
            Some(NetworkThroughput {
                received_per_second: 1023.6,
                transmitted_per_second: 0.2,
                received_total: 10,
                transmitted_total: 20,
            }),
            UNIX_EPOCH + Duration::from_millis(1500),
        );
        assert_eq!(
            value,
            json!({
                "timestamp": 1500,
                "cpu": { "usage": 12.3 },
                "memory": { "used": 4, "total": 16 },
                "network": {
                    "receivedPerSecond": 1024.0,
                    "transmittedPerSecond": 0.0,
                    "receivedTotal": 10,
                    "transmittedTotal": 20,
                },
            })
        );
    }

    #[test]
    fn what_cannot_be_read_is_null() {
        let value = to_json(None, None, UNIX_EPOCH);
        assert_eq!(value["cpu"], Value::Null);
        assert_eq!(value["memory"], Value::Null);
        assert_eq!(value["network"], Value::Null);
    }

    #[test]
    fn close_samples_share_one_reading() {
        let stats = SystemStats::default();
        let Ok(first) = stats.sample() else {
            return; // Nothing to read on this machine.
        };
        let second = stats.sample().expect("a second sample");
        assert_eq!(first, second);
    }
}
