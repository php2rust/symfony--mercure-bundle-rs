//! Port of `Symfony\Bundle\MercureBundle\DataCollector\MercureDataCollector`:
//! the updates the traceable hubs published during a request.
//!
//! The data are kept typed for Rust callers, and as PHP's `$this->data`
//! array for the templates and the profile that a storage writes.
//!
//! Upstream: symfony/mercure-bundle src/DataCollector/MercureDataCollector.php

#![expect(
    clippy::disallowed_types,
    reason = "the traceable hubs are shared services (Arc)"
)]

use std::any::Any;
use std::sync::Arc;

use mercure::debug::Message;
use mercure::debug::traceable_hub::TraceableHub;
use php2rs_compatibility_tools::value::object::GenericObject;
use php2rs_compatibility_tools::value::{Key, PhpArray, PhpObject as _, Value, php_array};
use symfony_http_foundation::request::Request;
use symfony_http_foundation::response::Response;
use symfony_http_kernel::data_collector::{DataCollector, DataCollectorInterface};
use symfony_http_kernel::exception::Throwable;
use symfony_http_kernel::profiler::collector::ProfiledCollector;
use symfony_http_kernel::template_getters;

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

impl HubData {
    /// The data as PHP's array; an update is stored with its properties.
    fn to_value(&self) -> Value {
        let messages = self.messages.iter().map(|message| {
            Value::Array(php_array![
                "object" => Value::new_object(GenericObject::new(
                    message.object.class(),
                    message.object.properties(),
                )),
                "duration" => message.duration.as_f64(),
                "memory" => message.memory,
            ])
        });
        Value::Array(php_array![
            "count" => count_value(self.count),
            "duration" => self.duration,
            "memory" => self.memory,
            "messages" => Value::Array(PhpArray::list(messages)),
        ])
    }
}

impl Data {
    /// `$this->data`.
    fn to_value(&self) -> Value {
        let mut data = php_array![
            "count" => count_value(self.count),
            "duration" => self.duration,
            "memory" => self.memory,
        ];
        if let Some(hubs) = &self.hubs {
            let mut by_name = PhpArray::new();
            for (name, hub) in hubs {
                by_name.insert(name.as_str(), hub.to_value());
            }
            data.insert("hubs", Value::Array(by_name));
        }
        Value::Array(data)
    }
}

/// A count as an `int`.
fn count_value(count: usize) -> Value {
    Value::Int(i64::try_from(count).unwrap_or(i64::MAX))
}

/// `final class MercureDataCollector extends DataCollector`.
#[derive(Debug, Clone, Default)]
pub struct MercureDataCollector {
    base: DataCollector,
    hubs: Vec<(String, Arc<TraceableHub>)>,
    data: Option<Data>,
}

impl MercureDataCollector {
    /// `new MercureDataCollector($hubs)`: the traceable hubs, by name.
    pub fn new(hubs: Vec<(String, Arc<TraceableHub>)>) -> Self {
        Self {
            base: DataCollector::new(),
            hubs,
            data: None,
        }
    }

    /// A collector made again from its `__serialize()` data (a profile
    /// read back from a storage): the templates read its data; the typed
    /// getters have none.
    pub fn from_serialized(data: &PhpArray) -> Self {
        let mut collector = Self::default();
        collector.base.unserialize(data);
        collector
    }

    /// `$this->data[$key]`.
    fn value(&self, key: &str) -> Value {
        match &self.base.data {
            Value::Array(data) => data.get(&Key::from(key)).cloned().unwrap_or_default(),
            _ => Value::Null,
        }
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

        self.base.data = data.to_value();
        self.data = Some(data);
    }

    fn get_name(&self) -> String {
        "mercure".to_owned()
    }

    fn reset(&mut self) {
        self.base.data = Value::Array(PhpArray::new());
        self.data = None;
    }
}

impl ProfiledCollector for MercureDataCollector {
    fn class(&self) -> &str {
        CLASS
    }

    template_getters! { self, _arguments;
        "count" => self.value("count"),
        "getDuration" => self.value("duration"),
        "getMemory" => self.value("memory"),
        "getHubs" => self.value("hubs"),
    }

    fn serialize(&self) -> PhpArray {
        self.base.serialize()
    }

    fn clone_collector(&self) -> Box<dyn ProfiledCollector> {
        Box::new(self.clone())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
