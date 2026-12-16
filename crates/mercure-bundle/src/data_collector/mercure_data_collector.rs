//! Port of `Symfony\Bundle\MercureBundle\DataCollector\MercureDataCollector`:
//! the updates the traceable hubs published during a request.
//!
//! The data are kept typed, not as PHP's `$this->data` array: the
//! profiler's serialization of the collector (`Data` clones of the
//! updates) is not ported.
//!
//! Upstream: symfony/mercure-bundle src/DataCollector/MercureDataCollector.php

#![expect(
    clippy::disallowed_types,
    reason = "the traceable hubs are shared services (Arc)"
)]

use std::sync::Arc;

use mercure::debug::Message;
use mercure::debug::traceable_hub::TraceableHub;
use symfony_http_foundation::request::Request;
use symfony_http_foundation::response::Response;
use symfony_http_kernel::data_collector::DataCollectorInterface;
use symfony_http_kernel::exception::Throwable;

/// `MercureDataCollector::class`.
pub const CLASS: &str = "Symfony\\Bundle\\MercureBundle\\DataCollector\\MercureDataCollector";

/// `$this->data['hubs'][$name]`.
#[derive(Debug, Clone)]
pub struct HubData {
    /// `'count'`.
    pub count: usize,
    /// `'duration'`.
    pub duration: f64,
    /// `'memory'`.
    pub memory: i64,
    /// `'messages'`.
    pub messages: Vec<Message>,
}

/// `$this->data` after `collect()`.
#[derive(Debug, Clone, Default)]
struct Data {
    count: usize,
    duration: f64,
    memory: i64,
    hubs: Option<Vec<(String, HubData)>>,
}

/// `final class MercureDataCollector extends DataCollector`.
#[derive(Debug)]
pub struct MercureDataCollector {
    hubs: Vec<(String, Arc<TraceableHub>)>,
    data: Option<Data>,
}

impl MercureDataCollector {
    /// `new MercureDataCollector($hubs)`: the traceable hubs, by name.
    pub const fn new(hubs: Vec<(String, Arc<TraceableHub>)>) -> Self {
        Self { hubs, data: None }
    }

    /// `count()`: `None` before `collect()`, where PHP reads an undefined
    /// key.
    pub fn count(&self) -> Option<usize> {
        self.data.as_ref().map(|d| d.count)
    }

    /// `getDuration()`.
    pub fn duration(&self) -> Option<f64> {
        self.data.as_ref().map(|d| d.duration)
    }

    /// `getMemory()`.
    pub fn memory(&self) -> Option<i64> {
        self.data.as_ref().map(|d| d.memory)
    }

    /// `getHubs()`: `None` where PHP reads an undefined key (no hub, or
    /// before `collect()`).
    pub fn hubs(&self) -> Option<&[(String, HubData)]> {
        self.data.as_ref().and_then(|d| d.hubs.as_deref())
    }
}

impl DataCollectorInterface for MercureDataCollector {
    fn collect(
        &mut self,
        _request: &Request,
        _response: &Response,
        _exception: Option<&Throwable>,
    ) {
        let mut data = Data::default();

        for (name, hub) in &self.hubs {
            let messages = hub.messages();
            data.duration += hub.duration();
            data.memory += hub.memory();
            data.count += messages.len();
            data.hubs.get_or_insert_with(Vec::new).push((
                name.clone(),
                HubData {
                    count: hub.count(),
                    duration: hub.duration(),
                    memory: hub.memory(),
                    messages,
                },
            ));
        }

        self.data = Some(data);
    }

    fn get_name(&self) -> String {
        "mercure".to_owned()
    }

    fn reset(&mut self) {
        self.data = None;
    }
}
