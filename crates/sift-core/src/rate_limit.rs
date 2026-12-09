//! Client-side pacing for hosted AI providers (port of `ai_rate_limit.py`).
//!
//! A local llama-server has no rate limit worth the name: it answers as fast
//! as the GPU allows and queues the rest. A hosted provider meters every
//! request, and on a free tier the meter is tight enough to matter -- Gemini
//! Flash's free tier has been ten requests a minute. Sending faster than that
//! is not faster; it buys a 429 per excess request, and each 429 is a round
//! trip spent learning nothing.
//!
//! So the client paces itself under a known ceiling, and still treats a 429
//! as information when one arrives anyway (another process sharing the key, a
//! limit lowered since the preset was written): the provider's own retry delay
//! pushes the next permitted request back for every caller, not only the one
//! refused.
//!
//! Not bridged: an asyncio limiter cannot usefully be driven from Rust
//! futures, or the reverse. This is the native version for `sift-ai`, generic
//! over its clock and sleep exactly as the Python one is injectable, and
//! independent of any one async runtime.

use std::collections::VecDeque;
use std::future::Future;
use std::sync::Mutex as SyncMutex;

use futures::lock::Mutex;

/// Length of the rolling window, in seconds.
pub const WINDOW_SECONDS: f64 = 60.0;

/// Construction or arithmetic Python would refuse.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RateLimitError {
    /// A ceiling below one request a minute.
    #[error("requests_per_minute must be at least 1")]
    ZeroRate,
    /// `base * 2 ** n` with `2 ** n` beyond what a float holds, where Python
    /// raises `OverflowError`.
    #[error("int too large to convert to float")]
    Overflow,
}

/// At most `requests_per_minute` request starts in any rolling minute.
///
/// A sliding window over actual start times, not a token bucket refilled at
/// R/60 per second. The two agree on the average and differ on bursts, and the
/// burst is what a provider's per-minute counter sees: a bucket would let a
/// run that idled for a minute fire R requests at once and then pace, which is
/// exactly what a minute-window counter accepts. The window does the same with
/// nothing to tune.
pub struct RequestRateLimiter<C, S> {
    requests_per_minute: usize,
    clock: C,
    sleep: S,
    /// Held across the sleep, like the `asyncio.Lock` it replaces, so waiting
    /// callers are admitted one at a time.
    starts: Mutex<VecDeque<f64>>,
    /// Written by [`Self::defer`] without the async lock, as in Python.
    not_before: SyncMutex<f64>,
}

impl<C, S, F> RequestRateLimiter<C, S>
where
    C: Fn() -> f64,
    S: Fn(f64) -> F,
    F: Future<Output = ()>,
{
    /// A limiter reading time from `clock` (seconds, monotonic) and waiting
    /// with `sleep`.
    pub fn new(requests_per_minute: i64, clock: C, sleep: S) -> Result<Self, RateLimitError> {
        if requests_per_minute < 1 {
            return Err(RateLimitError::ZeroRate);
        }
        Ok(Self {
            requests_per_minute: usize::try_from(requests_per_minute).unwrap_or(usize::MAX),
            clock,
            sleep,
            starts: Mutex::new(VecDeque::new()),
            not_before: SyncMutex::new(0.0),
        })
    }

    /// The configured ceiling.
    pub const fn requests_per_minute(&self) -> usize {
        self.requests_per_minute
    }

    fn not_before(&self) -> f64 {
        *self
            .not_before
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Wait until one more request may start, then record that it did.
    pub async fn acquire(&self) {
        let mut starts = self.starts.lock().await;
        loop {
            let now = (self.clock)();
            while starts
                .front()
                .is_some_and(|&start| now - start >= WINDOW_SECONDS)
            {
                starts.pop_front();
            }
            let mut wait = self.not_before() - now;
            if starts.len() >= self.requests_per_minute
                && let Some(&oldest) = starts.front()
            {
                wait = wait.max(oldest + WINDOW_SECONDS - now);
            }
            if wait <= 0.0 {
                starts.push_back(now);
                return;
            }
            (self.sleep)(wait).await;
        }
    }

    /// Hold every caller back for `seconds`, because the provider said so.
    pub fn defer(&self, seconds: f64) {
        if seconds <= 0.0 {
            return;
        }
        let until = (self.clock)() + seconds;
        let mut not_before = self
            .not_before
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *not_before = not_before.max(until);
    }
}

/// Exponential backoff with full jitter, for retry `attempt` (1-based).
///
/// Full jitter rather than a fixed doubling: several requests refused in the
/// same instant would otherwise all come back in the same later instant and
/// be refused together again. `jitter` returns a value in `[0, 1)`.
pub fn backoff_delay(
    attempt: i64,
    base: f64,
    cap: f64,
    jitter: impl FnOnce() -> f64,
) -> Result<f64, RateLimitError> {
    let exponent = attempt.saturating_sub(1).max(0);
    // Python computes the integer 2 ** n exactly, then converts it to float
    // for the multiply; at n >= 1024 that conversion overflows.
    if exponent >= 1024 {
        return Err(RateLimitError::Overflow);
    }
    let power = 2f64.powi(i32::try_from(exponent).map_err(|_| RateLimitError::Overflow)?);
    let ceiling = cap.min(base * power);
    Ok(ceiling * (0.5 + 0.5 * jitter()))
}

/// [`backoff_delay`] with Python's defaults (`base=2.0`, `cap=60.0`) and a
/// random jitter.
pub fn default_backoff_delay(attempt: i64) -> Result<f64, RateLimitError> {
    backoff_delay(attempt, 2.0, 60.0, random_unit)
}

/// A uniform value in `[0, 1)` from 53 random bits, like `random.random`.
fn random_unit() -> f64 {
    let mut bytes = [0u8; 8];
    if getrandom::getrandom(&mut bytes).is_err() {
        use std::hash::{BuildHasher, RandomState};
        bytes = RandomState::new().hash_one(0u8).to_le_bytes();
    }
    let bits = u64::from_le_bytes(bytes) >> 11;
    // 2^53 is exactly representable, and `bits < 2^53`.
    #[allow(clippy::cast_precision_loss)]
    let unit = bits as f64 / 9_007_199_254_740_992.0;
    unit
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Clone, Default)]
    struct FakeClock {
        now: Rc<RefCell<f64>>,
        slept: Rc<RefCell<Vec<f64>>>,
    }

    impl FakeClock {
        fn limiter(
            &self,
            rpm: i64,
        ) -> RequestRateLimiter<impl Fn() -> f64, impl Fn(f64) -> std::future::Ready<()>> {
            let now = self.now.clone();
            let (sleep_now, slept) = (self.now.clone(), self.slept.clone());
            let limiter = RequestRateLimiter::new(
                rpm,
                move || *now.borrow(),
                move |seconds| {
                    slept.borrow_mut().push(seconds);
                    *sleep_now.borrow_mut() += seconds;
                    std::future::ready(())
                },
            );
            limiter.unwrap_or_else(|_| unreachable!())
        }
    }

    #[test]
    fn admits_a_full_minute_then_waits_for_the_window() {
        let clock = FakeClock::default();
        let limiter = clock.limiter(3);
        futures::executor::block_on(async {
            for _ in 0..3 {
                limiter.acquire().await;
            }
            assert!(clock.slept.borrow().is_empty());
            limiter.acquire().await;
        });
        assert_eq!(*clock.slept.borrow(), [60.0]);
    }

    #[test]
    fn defer_holds_every_caller_back() {
        let clock = FakeClock::default();
        let limiter = clock.limiter(100);
        limiter.defer(12.0);
        limiter.defer(-5.0);
        futures::executor::block_on(limiter.acquire());
        assert_eq!(*clock.slept.borrow(), [12.0]);
    }

    #[test]
    fn rejects_a_zero_rate() {
        let made = RequestRateLimiter::new(0, || 0.0, |_| std::future::ready(()));
        assert_eq!(
            made.err().map(|e| e.to_string()).as_deref(),
            Some("requests_per_minute must be at least 1")
        );
    }

    #[test]
    fn backoff_grows_and_is_capped() {
        assert_eq!(backoff_delay(1, 2.0, 60.0, || 1.0), Ok(2.0));
        assert_eq!(backoff_delay(3, 2.0, 60.0, || 1.0), Ok(8.0));
        assert_eq!(backoff_delay(20, 2.0, 60.0, || 1.0), Ok(60.0));
        assert_eq!(backoff_delay(3, 2.0, 60.0, || 0.0), Ok(4.0));
        assert_eq!(backoff_delay(0, 2.0, 60.0, || 1.0), Ok(2.0));
        assert_eq!(backoff_delay(1023, 2.0, 60.0, || 1.0), Ok(60.0));
        assert_eq!(
            backoff_delay(1025, 2.0, 60.0, || 1.0),
            Err(RateLimitError::Overflow)
        );
        let random = default_backoff_delay(2).unwrap_or(0.0);
        assert!((2.0..4.0).contains(&random));
    }
}
