//! Stands in for the function `FrankenPHP` defines when its "mercure"
//! directive is enabled. Rust defines it per thread, and each test runs
//! in a thread of its own: upstream's isolated process.
//!
//! Upstream: symfony/mercure-bundle tests/Fixtures/mercure_publish.php

#![expect(
    clippy::doc_markdown,
    reason = "the upstream path in the Upstream line"
)]

use mercure::franken_php_hub::define_mercure_publish;

/// `mercure_publish(...)`.
fn mercure_publish(
    _topics: &[String],
    _data: &str,
    _private: bool,
    _id: Option<&str>,
    _type: Option<&str>,
    _retry: Option<i64>,
) -> String {
    "urn:uuid:published".to_owned()
}

/// `require __DIR__.'/Fixtures/mercure_publish.php'`.
pub fn require() {
    define_mercure_publish(mercure_publish);
}
