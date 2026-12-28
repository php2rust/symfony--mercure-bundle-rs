//! The ported upstream tests.
//!
//! Upstream: none

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    non_snake_case,
    reason = "test code; a panic is a test failure"
)]

mod dependency_injection;
mod event_listener;
mod hub_factory_test;
mod mercure_bundle_test;
mod service_objects_test;
mod support;
