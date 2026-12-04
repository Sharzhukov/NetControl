//! Shaping primitives shared by both conditioning paths.
//!
//! The same `Profile` drives the SOCKS5 proxy and the packet shaper, but the
//! units differ: in proxy mode `latency_ms` is a one-off delay per direction,
//! while in packet mode it is added to every packet (netem-style), which has
//! the same effect on round-trip time.
use crate::Profile;
use std::time::{Duration, Instant};

/// Small xorshift generator. Not cryptographic, but cheap, allocation-free and
/// good enough for jitter and probabilistic loss.
#[derive(Debug, Clone)]
pub struct Rng {
    state: u64,
}

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self {
            // A zero state would make xorshift produce only zeroes.
            state: if seed == 0 {
                0x9E37_79B9_7F4A_7C15
            } else {
                seed
            },
        }
    }

    pub fn from_entropy() -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64;
        let address = &nanos as *const u64 as u64;
        Self::new(nanos ^ address.rotate_left(17))
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.state = x;
        x
    }

    /// Uniform value in `0..bound`; returns zero when the bound is zero.
    pub fn below(&mut self, bound: u64) -> u64 {
        if bound == 0 {
            0
        } else {
            self.next_u64() % bound
        }
    }

    /// True with `percent` chance (0..=100).
    pub fn percent(&mut self, percent: u8) -> bool {
        if percent == 0 {
            false
        } else if percent >= 100 {
            true
        } else {
            self.below(100) < u64::from(percent)
        }
    }
}

/// Leaky bucket that turns a byte rate into a per-packet delay instead of a
/// hard drop, which keeps TCP usable while still capping throughput.
#[derive(Debug, Clone)]
pub struct TokenBucket {
    rate: f64,
    capacity: f64,
    tokens: f64,
    next_free: Instant,
}

impl TokenBucket {
    /// `rate` is bytes per second. Returns `None` when the rate is unlimited.
    pub fn new(rate: u64) -> Option<Self> {
        Self::new_at(rate, Instant::now())
    }

    /// Same as [`TokenBucket::new`] with an explicit start instant, which keeps
    /// timing-sensitive callers and tests deterministic.
    pub fn new_at(rate: u64, now: Instant) -> Option<Self> {
        if rate == 0 {
            return None;
        }
        let rate = rate as f64;
        Some(Self {
            rate,
            capacity: rate,
            tokens: rate,
            next_free: now,
        })
    }

    /// Configured rate in bytes per second.
    pub fn rate(&self) -> u64 {
        self.rate as u64
    }

    /// Account for `bytes` and return how long the caller should hold them.
    pub fn delay_for(&mut self, bytes: usize, now: Instant) -> Duration {
        if now > self.next_free {
            let elapsed = now.duration_since(self.next_free).as_secs_f64();
            self.tokens = (self.tokens + elapsed * self.rate).min(self.capacity);
            self.next_free = now;
        }
        let needed = bytes as f64;
        let wait = if self.tokens >= needed {
            self.tokens -= needed;
            Duration::ZERO
        } else {
            let deficit = needed - self.tokens;
            self.tokens = 0.0;
            Duration::from_secs_f64(deficit / self.rate)
        };
        self.next_free += wait;
        wait
    }
}

/// One packet's fate under a profile.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plan {
    pub delay: Duration,
    pub drop: bool,
    pub duplicate: bool,
}

/// Decide what happens to a single packet or stream chunk.
pub fn plan(profile: &Profile, rng: &mut Rng) -> Plan {
    let jitter = if profile.jitter_ms == 0 {
        0
    } else {
        rng.below(profile.jitter_ms + 1)
    };
    Plan {
        delay: Duration::from_millis(profile.latency_ms + jitter),
        drop: rng.percent(profile.loss_percent),
        duplicate: rng.percent(profile.duplicate_percent),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rng_is_deterministic_for_a_seed() {
        let mut left = Rng::new(42);
        let mut right = Rng::new(42);
        for _ in 0..16 {
            assert_eq!(left.next_u64(), right.next_u64());
        }
    }

    #[test]
    fn rng_stays_inside_the_requested_bound() {
        let mut rng = Rng::new(7);
        for _ in 0..10_000 {
            assert!(rng.below(10) < 10);
        }
        assert_eq!(rng.below(0), 0);
    }

    #[test]
    fn percent_bounds_are_exact() {
        let mut rng = Rng::new(1);
        assert!(!rng.percent(0));
        assert!(rng.percent(100));
    }

    #[test]
    fn percent_hits_are_roughly_proportional() {
        let mut rng = Rng::new(99);
        let hits = (0..100_000).filter(|_| rng.percent(25)).count();
        assert!((23_000..27_000).contains(&hits), "hits = {hits}");
    }

    #[test]
    fn unlimited_rate_never_delays() {
        assert!(TokenBucket::new(0).is_none());
    }

    #[test]
    fn token_bucket_paces_bytes_at_the_configured_rate() {
        let now = Instant::now();
        let mut bucket = TokenBucket::new_at(1000, now).unwrap();
        // The bucket starts full, so the first kilobyte is free.
        assert_eq!(bucket.delay_for(1000, now), Duration::ZERO);
        // The next kilobyte must wait one second.
        let wait = bucket.delay_for(1000, now);
        assert!((900..=1100).contains(&wait.as_millis()), "{wait:?}");
    }

    #[test]
    fn token_bucket_refills_over_time() {
        let now = Instant::now();
        let mut bucket = TokenBucket::new_at(1000, now).unwrap();
        bucket.delay_for(1000, now);
        let later = now + Duration::from_millis(500);
        let wait = bucket.delay_for(500, later);
        assert_eq!(wait, Duration::ZERO);
    }

    #[test]
    fn plan_combines_latency_and_jitter() {
        let profile = Profile {
            latency_ms: 100,
            jitter_ms: 20,
            ..Profile::default()
        };
        let mut rng = Rng::new(5);
        for _ in 0..1_000 {
            let plan = plan(&profile, &mut rng);
            let millis = plan.delay.as_millis() as u64;
            assert!((100..=120).contains(&millis), "{millis}");
            assert!(!plan.drop);
            assert!(!plan.duplicate);
        }
    }

    #[test]
    fn plan_honours_loss_and_duplication() {
        let profile = Profile {
            loss_percent: 100,
            duplicate_percent: 100,
            ..Profile::default()
        };
        let mut rng = Rng::new(11);
        let plan = plan(&profile, &mut rng);
        assert!(plan.drop && plan.duplicate);
    }
}
