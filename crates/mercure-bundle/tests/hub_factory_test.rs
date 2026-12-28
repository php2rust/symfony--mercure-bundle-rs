//! Port of tests/HubFactoryTest.php.
//!
//! Upstream: symfony/mercure-bundle tests/HubFactoryTest.php

#![expect(
    clippy::disallowed_types,
    reason = "token factories and providers are shared services (Arc)"
)]

use std::any::Any;
use std::sync::{Arc, Mutex};

use mercure::franken_php_hub::FrankenPhpHub;
use mercure::hub::Hub;
use mercure::jwt::static_token_provider::StaticTokenProvider;
use mercure::jwt::token_factory_interface::TokenFactoryInterface;
use mercure::jwt::token_provider_interface::TokenProviderInterface;
use mercure::update::Update;
use mercure::{Grant, ProtocolVersion};
use mercure_bundle::hub_factory::{self, HubArguments};
use php2rs_compatibility_tools::value::{PhpArray, Value};
use rstest::rstest;

#[test]
fn testUrlSelectsARemoteHub() {
    let hub = hub_factory::create(HubArguments {
        url: Some("https://demo.mercure.rocks/hub".to_owned()),
        token_provider: Some(Arc::new(StaticTokenProvider::new("foo.bar.baz"))),
        public_url: Some("https://example.com/.well-known/mercure".to_owned()),
        cookie_name: Some("custom_cookie".to_owned()),
        protocol_version: Some(ProtocolVersion::V1),
        ..HubArguments::default()
    })
    .unwrap();

    assert!((hub.as_ref() as &dyn Any).downcast_ref::<Hub>().is_some());
    assert_eq!(
        hub.as_remote().unwrap().url().unwrap(),
        "https://demo.mercure.rocks/hub"
    );
    assert_eq!(hub.public_url(), "https://example.com/.well-known/mercure");
    assert_eq!(hub.cookie_name(), "custom_cookie");
    assert_eq!(hub.protocol_version(), ProtocolVersion::V1);
}

#[test]
fn testUrlWithoutATokenProviderThrows() {
    let error = hub_factory::create(HubArguments {
        url: Some("https://demo.mercure.rocks/hub".to_owned()),
        protocol_version: Some(ProtocolVersion::Legacy),
        ..HubArguments::default()
    })
    .unwrap_err();

    assert!(error.is_instance_of("LogicException"));
    assert!(
        error
            .message()
            .contains("needs a JSON Web Token to publish with")
    );
}

/// The case behind #120: `MERCURE_URL` is defined but empty, which Docker
/// Compose has no way to tell apart from unset, so an empty string has to
/// select the built-in hub too.
#[rstest]
#[case::unset(None)]
#[case::empty_environment_variable(Some(""))]
fn testAnEmptyUrlSelectsTheBuiltinHub(#[case] url: Option<&str>) {
    let hub = hub_factory::create(HubArguments {
        url: url.map(str::to_owned),
        public_url: Some("https://example.com/.well-known/mercure".to_owned()),
        protocol_version: Some(ProtocolVersion::Legacy),
        ..HubArguments::default()
    })
    .unwrap();

    assert!(
        (hub.as_ref() as &dyn Any)
            .downcast_ref::<FrankenPhpHub>()
            .is_some()
    );
    assert_eq!(hub.public_url(), "https://example.com/.well-known/mercure");
}

/// Creating the built-in hub must not need `FrankenPHP`: `HubRegistry`
/// creates every hub, also under the CLI (e.g. for the Twig extension
/// during cache:warmup). Only publishing does.
#[test]
fn testTheBuiltinHubOnlyNeedsFrankenPhpToPublish() {
    let hub = hub_factory::create(HubArguments {
        public_url: Some("https://example.com/.well-known/mercure".to_owned()),
        protocol_version: Some(ProtocolVersion::Legacy),
        ..HubArguments::default()
    })
    .unwrap();

    let error = hub
        .publish(&Update::new(
            "https://example.com/books/1",
            "data",
            false,
            None,
            None,
            None,
        ))
        .unwrap_err();

    assert!(error.is_instance_of("Symfony\\Component\\Mercure\\Exception\\RuntimeException"));
    assert!(
        error
            .message()
            .contains("The mercure_publish() function is not available")
    );
}

#[test]
fn testTheBuiltinHubWithoutAPublicUrlThrows() {
    let error = hub_factory::create(HubArguments {
        protocol_version: Some(ProtocolVersion::Legacy),
        ..HubArguments::default()
    })
    .unwrap_err();

    assert!(error.is_instance_of("LogicException"));
    assert!(error.message().contains("set the \"public_url\" option"));
}

/// The anonymous factory: records the claims it was called with.
#[derive(Debug, Default)]
struct RecordingFactory {
    claims: Mutex<PhpArray>,
}

impl TokenFactoryInterface for RecordingFactory {
    fn create(&self, _grants: &[Grant], additional_claims: &PhpArray) -> mercure::Result<String> {
        *self.claims.lock().unwrap() = additional_claims.clone();
        Ok("foo.bar.baz".to_owned())
    }
}

#[rstest]
#[case::same_urls(
    &[Some("https://example.com/.well-known/mercure"), Some("https://example.com/.well-known/mercure")],
    Value::from("https://example.com/.well-known/mercure"),
)]
#[case::internal_and_public_urls(
    &[Some("http://mercure/.well-known/mercure"), Some("https://example.com/.well-known/mercure")],
    Value::Array(PhpArray::list([
        Value::from("http://mercure/.well-known/mercure"),
        Value::from("https://example.com/.well-known/mercure"),
    ])),
)]
#[case::unset_public_url(
    &[Some("http://mercure/.well-known/mercure"), None],
    Value::from("http://mercure/.well-known/mercure"),
)]
#[case::empty_urls(&[Some(""), None], Value::Null)]
fn testPublisherTokenAudience(#[case] audience: &[Option<&str>], #[case] expected: Value) {
    let factory = Arc::new(RecordingFactory::default());
    let audience: Vec<Option<String>> = audience.iter().map(|u| u.map(str::to_owned)).collect();

    hub_factory::create_publisher_token_provider(factory.clone(), Vec::new(), &audience)
        .get_jwt()
        .unwrap();

    let claims = factory.claims.lock().unwrap().clone();
    assert_eq!(
        claims.get(&"aud".into()).cloned().unwrap_or_default(),
        expected
    );
}
