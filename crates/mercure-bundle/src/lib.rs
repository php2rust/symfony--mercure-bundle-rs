//! Port of symfony/mercure-bundle: the Symfony bundle that configures
//! Mercure hubs, their JWT providers and factories, the Twig `mercure()`
//! function and the profiler data collector.
//!
//! Upstream: none

pub mod classes;
pub mod data_collector;
pub mod dependency_injection;
#[cfg(feature = "security-http")]
pub mod event_listener;
pub mod hub_factory;
pub mod mercure_bundle;
pub mod protocol_version;
pub mod service_objects;
