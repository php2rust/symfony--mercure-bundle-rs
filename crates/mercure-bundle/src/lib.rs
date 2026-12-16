//! Port of symfony/mercure-bundle: the Symfony bundle that configures
//! Mercure hubs, their JWT providers and factories, the Twig `mercure()`
//! function and the profiler data collector.
//!
//! Upstream: none

pub mod dependency_injection;
pub mod hub_factory;
pub mod protocol_version;
