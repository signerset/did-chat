use crate::{Error, Result};
use did_login_client::Error as SignError;
use rand::{Rng, SeedableRng, rngs::StdRng};
use std::{future::Future, time::Duration};
use tokio::time::{Instant, sleep, timeout_at};

const WINDOW: Duration = Duration::from_secs(15 * 60);

pub(super) async fn register<T, F>(mut attempt: impl FnMut() -> F) -> Result<T>
where
    F: Future<Output = std::result::Result<T, SignError>>,
{
    let deadline = Instant::now() + WINDOW;
    let mut backoff_ms = 1000u64;
    loop {
        if Instant::now() >= deadline {
            return Err(Error::SignupTimedOut);
        }
        let retry_after = match timeout_at(deadline, attempt()).await {
            Ok(Ok(value)) => return Ok(value),
            Ok(Err(
                SignError::SignupClosed { retry_after }
                | SignError::UpstreamUnavailable { retry_after }
                | SignError::OperationInProgress { retry_after },
            )) => retry_after,
            Ok(Err(error)) => return Err(error.into()),
            Err(_) => return Err(Error::SignupTimedOut),
        };
        let jittered_ms =
            StdRng::from_seed(crate::random_bytes()?).gen_range(backoff_ms / 2..=backoff_ms);
        let delay = Duration::from_millis(jittered_ms).max(retry_after.unwrap_or_default());
        sleep(delay.min(deadline.saturating_duration_since(Instant::now()))).await;
        backoff_ms = (backoff_ms * 2).min(30_000);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        cell::Cell,
        future::{pending, ready},
    };

    #[tokio::test(start_paused = true)]
    async fn h1_04_retries_only_typed_errors_and_honors_the_server_delay() {
        let mut attempts = Vec::new();
        let value = register(|| {
            attempts.push(Instant::now());
            ready(match attempts.len() {
                1 => Err(SignError::SignupClosed {
                    retry_after: Some(Duration::from_secs(4)),
                }),
                2 => Err(SignError::UpstreamUnavailable {
                    retry_after: Some(Duration::from_secs(5)),
                }),
                3 => Err(SignError::OperationInProgress {
                    retry_after: Some(Duration::from_secs(3)),
                }),
                _ => Ok(42),
            })
        })
        .await
        .unwrap();
        assert_eq!((value, attempts.len()), (42, 4));
        for (pair, minimum) in attempts.windows(2).zip([4, 5, 3]) {
            assert!(pair[1] - pair[0] >= Duration::from_secs(minimum));
        }
        for reason in [
            did_login_client::SignerError::Unavailable,
            did_login_client::SignerError::Cancelled,
            did_login_client::SignerError::Failed,
            did_login_client::SignerError::Misconfigured,
        ] {
            let attempts = Cell::new(0);
            let error = register(|| {
                attempts.set(attempts.get() + 1);
                ready(Err::<(), _>(SignError::Signer(reason)))
            })
            .await
            .unwrap_err();
            assert!(matches!(error, Error::SignIn(SignError::Signer(actual)) if actual == reason));
            assert_eq!(attempts.get(), 1);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn h1_06_provider_outage_returns_after_one_attempt() {
        let attempts = Cell::new(0);
        let failure = did_login_client::Failure {
            kind: did_login_client::FailureKind::TemporarilyUnavailable,
            http_status: Some(503),
            retry_after: Some(Duration::from_secs(12)),
            code: None,
        };
        let start = Instant::now();
        let error = register(|| {
            attempts.set(attempts.get() + 1);
            ready(Err::<(), _>(SignError::Http(failure.clone())))
        })
        .await
        .unwrap_err();
        assert_eq!(error.sign_in_failure(), Some(failure));
        assert_eq!((attempts.get(), start.elapsed()), (1, Duration::ZERO));
    }

    #[tokio::test(start_paused = true)]
    async fn h1_04_cancelling_setup_stops_retrying() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        let calls = Arc::new(AtomicUsize::new(0));
        let observed = Arc::clone(&calls);
        let cancellation = crate::CancellationToken::new();
        let signal = cancellation.clone();
        let setup = tokio::spawn(async move {
            signal
                .run_until_cancelled(register(|| {
                    observed.fetch_add(1, Ordering::SeqCst);
                    ready(Err::<(), _>(SignError::SignupClosed { retry_after: None }))
                }))
                .await
        });
        tokio::task::yield_now().await;
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        cancellation.cancel();
        assert!(setup.await.unwrap().is_none());
        tokio::time::advance(WINDOW).await;
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn h1_04_deadline_bounds_sleep_and_inflight_signing() {
        let count = Cell::new(0);
        let start = Instant::now();
        let value = register(|| {
            count.set(count.get() + 1);
            ready(Err::<(), _>(SignError::SignupClosed {
                retry_after: Some(Duration::MAX),
            }))
        })
        .await;
        assert!(matches!(value, Err(Error::SignupTimedOut)));
        assert_eq!(count.get(), 1);
        assert_eq!(start.elapsed(), WINDOW);
        let start = Instant::now();
        let mut attempts = 0;
        let value = register(|| {
            attempts += 1;
            let first = attempts == 1;
            async move {
                if first {
                    return Err(SignError::OperationInProgress {
                        retry_after: Some(WINDOW - Duration::from_secs(1)),
                    });
                }
                pending::<std::result::Result<(), SignError>>().await
            }
        })
        .await;
        assert!(matches!(value, Err(Error::SignupTimedOut)));
        assert_eq!(attempts, 2);
        assert_eq!(start.elapsed(), WINDOW);
    }

    #[tokio::test(start_paused = true)]
    async fn h1_04_backoff_stays_in_each_jitter_window() {
        let mut attempts = Vec::new();
        register(|| {
            attempts.push(Instant::now());
            ready(if attempts.len() == 9 {
                Ok(())
            } else {
                Err(SignError::SignupClosed { retry_after: None })
            })
        })
        .await
        .unwrap();
        for (pair, max_ms) in attempts
            .windows(2)
            .zip([1000, 2000, 4000, 8000, 16000, 30000, 30000, 30000])
        {
            let elapsed = (pair[1] - pair[0]).as_millis();
            assert!((max_ms / 2..=max_ms).contains(&elapsed));
        }
    }
}
