//! Waiting between tries: longer each time, never the same on two devices,
//! and never shorter than the service asked for.

use std::time::Duration;

/// A service that asks for more than this is asked again all the same.
const LONGEST_RETRY_AFTER: Duration = Duration::from_secs(15 * 60);

#[derive(Clone, Debug)]
pub(crate) struct Backoff {
    initial: Duration,
    max: Duration,
    failures: u32,
}

impl Backoff {
    pub fn new(initial: Duration, max: Duration) -> Self {
        Self {
            initial,
            max,
            failures: 0,
        }
    }

    pub fn failures(&self) -> u32 {
        self.failures
    }

    pub fn reset(&mut self) {
        self.failures = 0;
    }

    /// The wait after one more failure.
    pub fn next(&mut self, retry_after: Option<Duration>) -> Duration {
        let factor = 1u32 << self.failures.min(10);
        self.failures = self.failures.saturating_add(1);
        let wait = self.initial.saturating_mul(factor).min(self.max);
        // Half of it by chance, so devices that failed together do not come
        // back together.
        let wait = wait / 2 + random_part(wait / 2);
        match retry_after {
            Some(asked) => {
                let asked = asked.min(LONGEST_RETRY_AFTER);
                wait.max(asked + random_part(asked / 10))
            }
            None => wait,
        }
    }
}

fn random_part(of: Duration) -> Duration {
    let random = getrandom::u32().unwrap_or(u32::MAX / 2);
    of.mul_f64(f64::from(random) / f64::from(u32::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    #[test]
    fn waits_grow_to_a_limit_and_differ_between_devices() {
        let waits = |_: usize| {
            let mut backoff = Backoff::new(2 * SECOND, 60 * SECOND);
            (0..8).map(|_| backoff.next(None)).collect::<Vec<_>>()
        };
        let devices: Vec<Vec<Duration>> = (0..8).map(waits).collect();
        for device in &devices {
            for (n, wait) in device.iter().enumerate() {
                let full = (2 * SECOND * (1 << n)).min(60 * SECOND);
                assert!(*wait >= full / 2 && *wait <= full, "{n}: {wait:?}");
            }
        }
        assert!(devices.iter().any(|d| d[5] != devices[0][5]));
    }

    #[test]
    fn a_named_time_is_never_undercut() {
        let mut backoff = Backoff::new(2 * SECOND, 60 * SECOND);
        assert!(backoff.next(Some(120 * SECOND)) >= 120 * SECOND);
        assert!(backoff.next(Some(120 * SECOND)) <= 132 * SECOND);
        assert!(backoff.next(Some(Duration::from_secs(1 << 40))) <= 2 * LONGEST_RETRY_AFTER);
        backoff.reset();
        assert!(backoff.next(None) <= 2 * SECOND);
    }
}
