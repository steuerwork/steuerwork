//! Slows down guessing passwords.
//!
//! Failed logins are counted per user name, whether the account exists or
//! not, so the limit reveals nothing about which names exist, and per
//! client address. Behind a container's port mapping every browser comes
//! from the same address, so that limit is generous; the one per name
//! does the work. From the fifth failure within a quarter of an hour, each
//! further attempt waits for a time that doubles, from one minute up to a
//! quarter of an hour; a successful login clears the name. The counts live
//! in memory: a restart forgets them, which an attacker able to restart
//! the server doesn't need anyway.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long failures are remembered.
const WINDOW: Duration = Duration::from_secs(15 * 60);

/// Failures per name that are free; from the next one on, attempts wait.
const FREE_PER_NAME: u32 = 4;

/// Failures per client address that are free. Many people may share one.
const FREE_PER_ADDRESS: u32 = 50;

/// The longest wait.
const MAX_WAIT: Duration = Duration::from_secs(15 * 60);

/// At most this many names and addresses are tracked; the oldest go first.
const MAX_TRACKED: usize = 10_000;

#[derive(Clone, Copy, Debug)]
struct Failures {
    count: u32,
    last: Instant,
}

impl Failures {
    /// How long from `now` until the next attempt may be tried.
    fn wait(&self, free: u32, now: Instant) -> Duration {
        if self.count <= free {
            return Duration::ZERO;
        }
        let doublings = (self.count - free - 1).min(10);
        let wait = Duration::from_secs(60 * 2_u64.pow(doublings)).min(MAX_WAIT);
        (self.last + wait).saturating_duration_since(now)
    }
}

#[derive(Default)]
pub(super) struct Throttle {
    names: Mutex<HashMap<String, Failures>>,
    addresses: Mutex<HashMap<IpAddr, Failures>>,
}

impl Throttle {
    /// How long a login for `name` from `address` must still wait; zero
    /// if it may be tried now.
    pub(super) fn wait(&self, name: &str, address: Option<IpAddr>, now: Instant) -> Duration {
        let by_name = lock(&self.names)
            .get(&key(name))
            .filter(|failures| now.duration_since(failures.last) < WINDOW)
            .map_or(Duration::ZERO, |failures| failures.wait(FREE_PER_NAME, now));
        let by_address = address
            .and_then(|address| lock(&self.addresses).get(&address).copied())
            .filter(|failures| now.duration_since(failures.last) < WINDOW)
            .map_or(Duration::ZERO, |failures| {
                failures.wait(FREE_PER_ADDRESS, now)
            });
        by_name.max(by_address)
    }

    pub(super) fn failed(&self, name: &str, address: Option<IpAddr>, now: Instant) {
        count(&mut lock(&self.names), key(name), now);
        if let Some(address) = address {
            count(&mut lock(&self.addresses), address, now);
        }
    }

    /// A successful login clears its name; the address keeps its count.
    pub(super) fn succeeded(&self, name: &str) {
        lock(&self.names).remove(&key(name));
    }
}

/// The name as the login reads it, so „Erika“ and „erika “ count as one.
fn key(name: &str) -> String {
    name.trim().to_lowercase()
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    // Counting can't leave the map half-written; a panic elsewhere while
    // holding it doesn't make it wrong.
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn count<K: std::hash::Hash + Eq>(map: &mut HashMap<K, Failures>, key: K, now: Instant) {
    if map.len() >= MAX_TRACKED {
        map.retain(|_, failures| now.duration_since(failures.last) < WINDOW);
        if map.len() >= MAX_TRACKED {
            map.clear();
        }
    }
    let failures = map.entry(key).or_insert(Failures {
        count: 0,
        last: now,
    });
    if now.duration_since(failures.last) >= WINDOW {
        failures.count = 0;
    }
    failures.count += 1;
    failures.last = now;
}

/// A wait in words for the login page: „einer Minute“, „3 Minuten“.
pub(super) fn in_words(wait: Duration) -> String {
    match wait.as_secs().div_ceil(60) {
        0 | 1 => "einer Minute".to_owned(),
        minutes => format!("{minutes} Minuten"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: Duration = Duration::from_secs(60);

    #[test]
    fn four_failures_are_free_then_the_wait_doubles() {
        let throttle = Throttle::default();
        let start = Instant::now();
        let mut now = start;
        for _ in 0..4 {
            assert_eq!(throttle.wait("erika", None, now), Duration::ZERO);
            throttle.failed("Erika ", None, now);
        }
        assert_eq!(throttle.wait("erika", None, now), Duration::ZERO);
        throttle.failed("erika", None, now);
        assert_eq!(throttle.wait("ERIKA", None, now), MINUTE);
        now += MINUTE;
        assert_eq!(throttle.wait("erika", None, now), Duration::ZERO);
        throttle.failed("erika", None, now);
        assert_eq!(throttle.wait("erika", None, now), 2 * MINUTE);
        // Other names are not affected.
        assert_eq!(throttle.wait("max", None, now), Duration::ZERO);
        for _ in 0..10 {
            throttle.failed("erika", None, now);
        }
        assert_eq!(throttle.wait("erika", None, now), MAX_WAIT);
        // A quarter of an hour without attempts forgets them.
        assert_eq!(throttle.wait("erika", None, now + WINDOW), Duration::ZERO);
    }

    #[test]
    fn success_clears_the_name() {
        let throttle = Throttle::default();
        let now = Instant::now();
        for _ in 0..6 {
            throttle.failed("erika", None, now);
        }
        assert!(throttle.wait("erika", None, now) > Duration::ZERO);
        throttle.succeeded("Erika");
        assert_eq!(throttle.wait("erika", None, now), Duration::ZERO);
    }

    #[test]
    fn many_names_from_one_address_wait_too() {
        let throttle = Throttle::default();
        let now = Instant::now();
        let address = Some(IpAddr::from([127, 0, 0, 1]));
        for n in 0..FREE_PER_ADDRESS {
            throttle.failed(&format!("name{n}"), address, now);
        }
        assert_eq!(throttle.wait("neu", address, now), Duration::ZERO);
        throttle.failed("noch-einer", address, now);
        assert_eq!(throttle.wait("neu", address, now), MINUTE);
        assert_eq!(throttle.wait("neu", None, now), Duration::ZERO);
    }

    #[test]
    fn waits_read_as_minutes() {
        assert_eq!(in_words(Duration::from_secs(5)), "einer Minute");
        assert_eq!(in_words(MINUTE), "einer Minute");
        assert_eq!(in_words(MINUTE + Duration::from_secs(1)), "2 Minuten");
        assert_eq!(in_words(MAX_WAIT), "15 Minuten");
    }
}
