use std::time::Duration;

const DEFAULT_MAX_RETRIES: u32 = 1;
const DEFAULT_MAX_WAIT: Duration = Duration::from_secs(60);

/// How to handle HTTP 429 (rate limited) responses.
///
/// When Oura answers 429 with a `Retry-After` header, the client sleeps for
/// that long and retries, as long as retries remain and the wait is at most
/// [`max_wait`](Self::max_wait). Otherwise it returns
/// [`Error::RateLimited`](crate::Error::RateLimited) right away. A missing or
/// unparseable `Retry-After` is never retried.
///
/// The default is one retry, waiting at most 60 seconds, so that a
/// command-line tool does not hang silently for minutes.
///
/// ```
/// use std::time::Duration;
/// use ouraring::RetryPolicy;
///
/// let patient = RetryPolicy::default()
///     .with_max_retries(3)
///     .with_max_wait(Duration::from_secs(120));
/// assert_eq!(patient.max_retries(), 3);
/// assert_eq!(RetryPolicy::none().max_retries(), 0);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RetryPolicy {
    max_retries: u32,
    max_wait: Duration,
}

impl RetryPolicy {
    /// Creates a policy that retries up to `max_retries` times, each time
    /// only if Oura asks to wait no longer than `max_wait`.
    pub const fn new(max_retries: u32, max_wait: Duration) -> Self {
        Self {
            max_retries,
            max_wait,
        }
    }

    /// A policy that never retries.
    pub const fn none() -> Self {
        Self::new(0, Duration::ZERO)
    }

    /// Returns a copy with a different number of retries.
    pub const fn with_max_retries(self, max_retries: u32) -> Self {
        Self {
            max_retries,
            ..self
        }
    }

    /// Returns a copy with a different longest acceptable wait.
    pub const fn with_max_wait(self, max_wait: Duration) -> Self {
        Self { max_wait, ..self }
    }

    /// How many times a rate-limited request is retried.
    pub const fn max_retries(&self) -> u32 {
        self.max_retries
    }

    /// The longest `Retry-After` the client is willing to sleep for.
    pub const fn max_wait(&self) -> Duration {
        self.max_wait
    }

    /// Returns how long to sleep before the next retry, given how many
    /// retries were already done, or `None` to give up.
    pub(crate) fn wait_before_retry(
        &self,
        retries_done: u32,
        retry_after: Option<Duration>,
    ) -> Option<Duration> {
        let wait = retry_after?;
        (retries_done < self.max_retries && wait <= self.max_wait).then_some(wait)
    }
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_RETRIES, DEFAULT_MAX_WAIT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_one_retry_within_a_minute() {
        let policy = RetryPolicy::default();
        assert_eq!(policy.max_retries(), 1);
        assert_eq!(policy.max_wait(), Duration::from_secs(60));
    }

    #[test]
    fn waits_only_when_allowed() {
        let policy = RetryPolicy::default();
        let secs = Duration::from_secs;
        assert_eq!(policy.wait_before_retry(0, Some(secs(5))), Some(secs(5)));
        assert_eq!(policy.wait_before_retry(0, Some(secs(60))), Some(secs(60)));
        assert_eq!(policy.wait_before_retry(0, Some(secs(61))), None);
        assert_eq!(policy.wait_before_retry(1, Some(secs(5))), None);
        assert_eq!(policy.wait_before_retry(0, None), None);
        assert_eq!(
            RetryPolicy::none().wait_before_retry(0, Some(secs(0))),
            None
        );
    }
}
