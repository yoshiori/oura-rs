//! Helpers shared by the integration tests.

use std::time::Duration;

/// Paging bugs tend to loop forever; fail the test instead of hanging.
pub async fn within_test_timeout<T>(future: impl std::future::Future<Output = T>) -> T {
    const PAGING_TEST_TIMEOUT: Duration = Duration::from_secs(5);
    tokio::time::timeout(PAGING_TEST_TIMEOUT, future)
        .await
        .expect("paging did not finish in time; is it looping?")
}
