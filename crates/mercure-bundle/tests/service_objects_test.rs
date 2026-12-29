//! The services a container creates from the bundle's definitions.
//!
//! Upstream: none

#![expect(
    clippy::disallowed_types,
    reason = "hubs are shared services (Arc), as in PHP"
)]

use std::sync::Arc;

use mercure::debug::traceable_hub::TraceableHub;
use mercure::hub_interface::HubInterface as _;
use mercure::jwt::static_token_provider::StaticTokenProvider;
use mercure::mock_hub::{MockHub, MockHubOptions};
use mercure::update::Update;
use mercure_bundle::classes::{DISCOVERY, HUB, HUB_REGISTRY, UPDATE_HANDLER};
use mercure_bundle::data_collector::mercure_data_collector::{
    CLASS as MERCURE_DATA_COLLECTOR, MercureDataCollector,
};
use mercure_bundle::service_objects::{HubObject, discovery_of};
use php2rs_compatibility_tools::value::{PhpArray, Value, php_array};
#[cfg(feature = "notifier")]
use symfony_dependency_injection::class_metadata::ClassRegistry;
use symfony_dependency_injection::{ContainerBuilder, InvalidBehavior};
use symfony_http_foundation::request::Request;
use symfony_http_foundation::response::Response;
use symfony_http_kernel::data_collector::DataCollectorInterface as _;
use symfony_http_kernel::profiler::collector::ProfiledCollector as _;
use symfony_stopwatch::Stopwatch;

use crate::support::container;

/// A hub that answers every update with its first topic and its data.
fn hub() -> Arc<MockHub> {
    Arc::new(MockHub::new(
        "https://example.com/.well-known/mercure",
        Arc::new(StaticTokenProvider::new("token")),
        |update| Ok(format!("{}: {}", update.topics()[0], update.data())),
        MockHubOptions::default(),
    ))
}

/// `new Update('https://example.com/book/1', 'Hi')`.
fn update() -> Update {
    Update::new("https://example.com/book/1", "Hi", false, None, None, None)
}

/// The service of `class` that `container` creates with `arguments`.
fn create(container: &mut ContainerBuilder, class: &str, arguments: Vec<Value>) -> Value {
    let definition = container.register(class, Some(class)).unwrap();
    for argument in arguments {
        definition.add_argument(argument);
    }
    container
        .get(class, InvalidBehavior::Exception)
        .unwrap()
        .unwrap()
}

#[test]
fn the_update_handler_publishes_the_message() {
    let mut container = container(&PhpArray::new());
    let handler = create(
        &mut container,
        UPDATE_HANDLER,
        vec![HubObject::value(HUB, hub())],
    );
    let object = handler.as_object().unwrap();

    let update = Value::new_object(update());
    let id = object.call_method("__invoke", &[update]).unwrap().unwrap();
    assert_eq!(Value::from("https://example.com/book/1: Hi"), id);

    let error = object
        .call_method("__invoke", &[Value::Int(1)])
        .unwrap()
        .unwrap_err();
    assert_eq!("TypeError", error.class);
}

#[test]
fn the_discovery_service_adds_the_link_of_the_hub() {
    let mut container = container(&PhpArray::new());
    let registry = create(
        &mut container,
        HUB_REGISTRY,
        vec![HubObject::value(HUB, hub())],
    );
    let discovery = create(&mut container, DISCOVERY, vec![registry]);
    let mut request = Request::create("https://example.com/").unwrap();
    discovery_of(&discovery)
        .unwrap()
        .add_link(&mut request, None)
        .unwrap();
    assert!(!request.attributes().get("_links", Value::Null).is_null());
}

#[test]
fn the_collector_gives_the_templates_its_data() {
    let traceable = Arc::new(TraceableHub::new(hub(), Arc::new(Stopwatch::new(true))));
    traceable.publish(&update()).unwrap();

    // the container makes the service from the hubs by name
    let mut container = container(&PhpArray::new());
    let service = create(
        &mut container,
        MERCURE_DATA_COLLECTOR,
        vec![Value::Array(php_array![
            "default" => HubObject::traceable_value(Arc::clone(&traceable)),
        ])],
    );
    assert_eq!(MERCURE_DATA_COLLECTOR, service.as_object().unwrap().class());

    let mut collector = MercureDataCollector::new(vec![("default".to_owned(), traceable)]);
    let request = Request::create("https://example.com/").unwrap();
    collector.collect(&request, &Response::default(), None);

    // a profile read back from a storage has the same data
    let stored = MercureDataCollector::from_serialized(&collector.serialize());
    for collector in [&collector, &stored] {
        let get = |name: &str| collector.call_template_method(name, &[]).unwrap().unwrap();
        assert_eq!(Value::Int(1), get("count"));
        let hubs = get("getHubs");
        let hub = hubs.as_array().unwrap().get(&"default".into()).unwrap();
        let messages = hub.as_array().unwrap().get(&"messages".into()).unwrap();
        let message = messages.as_array().unwrap().values().next().unwrap();
        let update = message.as_array().unwrap().get(&"object".into()).unwrap();
        assert_eq!(
            Some(&Value::from("Hi")),
            update.as_object().unwrap().properties().get(&"data".into())
        );
    }
}

/// The factory that symfony/notifier's bundle declares, in its `Transport`
/// service: a chat message goes to the hub of the DSN.
#[cfg(feature = "notifier")]
#[test]
fn the_notifier_sends_a_chat_message_to_a_hub() {
    use mercure_bundle::service_objects::register_classes;
    use mercure_notifier::MercureTransportFactory;
    use symfony_notifier::Transport;
    use symfony_notifier::dependency_injection::{self, transport_of};
    use symfony_notifier::test::messages::chat;

    let mut container = container(&PhpArray::new());
    let mut registry = ClassRegistry::new();
    register_classes(&mut registry);
    dependency_injection::register_classes(&mut registry);
    container.set_class_registry(Arc::new(registry));

    let hub = HubObject::value(HUB, hub());
    let hubs = php_array!["default" => hub.clone()];
    let registry = create(&mut container, HUB_REGISTRY, vec![hub, hubs.into()]);
    let arguments = vec![registry, Value::Null, Value::Null];
    let factory = create(&mut container, MercureTransportFactory::CLASS, arguments);
    let transports = create(
        &mut container,
        Transport::CLASS,
        vec![php_array![factory].into()],
    );

    let dsn = Value::from("mercure://default?topic=/news");
    let transport = transports
        .as_object()
        .unwrap()
        .call_method("fromString", &[dsn])
        .unwrap()
        .unwrap();
    let sent = transport_of(&transport)
        .unwrap()
        .send(&chat("Hi"))
        .unwrap()
        .unwrap();

    let data = r#"{"@context":"https:\/\/www.w3.org\/ns\/activitystreams","type":"Announce","summary":"Hi","mediaType":"application\/json","content":null}"#;
    assert_eq!(sent.get_message_id(), Some(format!("/news: {data}")));
}
