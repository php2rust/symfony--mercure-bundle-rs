//! Port of tests/DependencyInjection/ConfigurationTest.php.
//!
//! Upstream: symfony/mercure-bundle tests/DependencyInjection/ConfigurationTest.php

use mercure::ProtocolVersion;
use mercure_bundle::dependency_injection::configuration::Configuration;
use mercure_bundle::protocol_version::case;
use php2rs_compatibility_tools::value::{PhpArray, Value, php_array};
use rstest::rstest;
use symfony_config::{Error, Processor};

/// `process($config)`.
fn process(config: PhpArray) -> Result<PhpArray, Error> {
    Processor::new().process_configuration(&Configuration, &PhpArray::list([Value::Array(config)]))
}

/// `$config['hubs']['default'][$key]`.
fn hub_option(config: &PhpArray, path: &[&str]) -> Value {
    let mut value = Value::Array(config.clone());
    for key in ["hubs", "default"].iter().chain(path) {
        value = value
            .as_array()
            .and_then(|a| a.get(&(*key).into()))
            .cloned()
            .unwrap_or_default();
    }
    value
}

/// A hub config with `url` and a `jwt` value, plus `extra`.
fn hub(extra: &PhpArray) -> PhpArray {
    let mut hub = php_array![
        "url" => "https://demo.mercure.rocks/hub",
        "jwt" => "foo.bar.baz",
    ];
    for (key, value) in extra.iter() {
        hub.insert(key.clone(), value.clone());
    }
    php_array!["hubs" => php_array!["default" => hub]]
}

#[test]
fn testUrlAndPublicUrlDefaultToNull() {
    let config = process(hub(&PhpArray::new())).unwrap();

    assert!(hub_option(&config, &["public_url"]).is_null());

    let config = process(php_array![
        "hubs" => php_array![
            "default" => php_array!["public_url" => "https://demo.mercure.rocks/hub"],
        ],
    ])
    .unwrap();

    // no "url", and therefore no "jwt" required: HubFactory reads that
    // as the built-in hub
    assert!(hub_option(&config, &["url"]).is_null());
}

#[test]
fn testProtocolVersionDefaultsToV1Value() {
    let config = process(hub(&PhpArray::new())).unwrap();

    assert!(hub_option(&config, &["protocol_version"]).identical(&case(ProtocolVersion::V1)));
    assert!(hub_option(&config, &["cookie_name"]).is_null());
}

#[test]
fn testProtocolVersionAcceptsExplicit10() {
    let config = process(hub(&php_array!["protocol_version" => "1.0"])).unwrap();

    assert!(hub_option(&config, &["protocol_version"]).identical(&case(ProtocolVersion::V1)));
}

#[test]
fn testProtocolVersionAcceptsEnumCase() {
    let config = process(hub(
        &php_array!["protocol_version" => case(ProtocolVersion::Legacy)],
    ))
    .unwrap();

    assert!(hub_option(&config, &["protocol_version"]).identical(&case(ProtocolVersion::Legacy)));
}

#[test]
fn testProtocolVersionRejectsInvalidValue() {
    let error = process(hub(&php_array!["protocol_version" => "2.0"])).unwrap_err();

    assert!(error.class().is_invalid_configuration());
}

#[test]
fn testCookieNameAcceptsExplicitValue() {
    let config = process(hub(&php_array!["cookie_name" => "custom_cookie"])).unwrap();

    assert_eq!(
        hub_option(&config, &["cookie_name"]),
        Value::from("custom_cookie")
    );
}

#[test]
fn testJwtClaimsAreAcceptedAndPassedThrough() {
    let config = process(hub(&php_array![
        "jwt" => php_array![
            "secret" => "!ChangeMe!",
            "claims" => php_array!["iss" => "https://example.com", "sub" => "https://example.com"],
        ],
        "protocol_version" => "1.0",
    ]))
    .unwrap();

    assert_eq!(
        hub_option(&config, &["jwt", "claims"]),
        Value::Array(php_array!["iss" => "https://example.com", "sub" => "https://example.com"])
    );
}

#[test]
fn testJwksUriAcceptedWithProtocolVersion10() {
    let config = process(hub(&php_array![
        "jwt" => php_array!["jwks_uri" => "https://example.com/jwks.json", "key_id" => "key1"],
        "protocol_version" => "1.0",
    ]))
    .unwrap();

    assert_eq!(
        hub_option(&config, &["jwt", "jwks_uri"]),
        Value::from("https://example.com/jwks.json")
    );
    assert_eq!(hub_option(&config, &["jwt", "key_id"]), Value::from("key1"));
}

/// The hub's URL.
const URL: &str = "https://demo.mercure.rocks/hub";
/// The key set's URL.
const JWKS: &str = "https://example.com/jwks.json";

/// `assertInvalid($config, $path, $message)`.
fn assert_invalid(config: PhpArray, path: &str, message: &str) {
    let error = process(config).expect_err("The configuration is valid.");

    assert!(error.class().is_invalid_configuration());
    assert_eq!(
        String::from_utf8_lossy(error.get_message()),
        format!("Invalid configuration for path \"{path}\": {message}")
    );
}

#[rstest]
#[case::no_publisher_token_on_a_remote_hub(
    php_array!["url" => URL],
    "mercure.hubs.default",
    "You must specify at least one of \"publisher\", \"jwt\", and \"jwt_provider\".",
)]
#[case::jwt_with_publisher(
    php_array!["url" => URL, "jwt" => "!ChangeMe!", "publisher" => php_array!["value" => "!ChangeMe!"]],
    "mercure.hubs.default",
    "\"jwt\"/\"jwt_provider\" and \"publisher\"/\"subscriber\" cannot be used together.",
)]
#[case::jwt_with_subscriber(
    php_array!["url" => URL, "jwt" => "!ChangeMe!", "subscriber" => php_array!["secret" => "!ChangeMe!"]],
    "mercure.hubs.default",
    "\"jwt\"/\"jwt_provider\" and \"publisher\"/\"subscriber\" cannot be used together.",
)]
#[case::nothing_to_sign_with_in_jwt(
    php_array!["url" => URL, "jwt" => php_array!["publish" => PhpArray::list([Value::from("*")])]],
    "mercure.hubs.default.jwt",
    "You must specify at least one of \"jwt.value\", \"jwt.provider\", \"jwt.factory\", \"jwt.secret\", and \"jwt.jwks_uri\".",
)]
#[case::jwt_value_with_jwt_provider(
    php_array!["url" => URL, "jwt" => php_array!["value" => "!ChangeMe!", "provider" => "app.provider"]],
    "mercure.hubs.default.jwt",
    "\"jwt.value\" and \"jwt.provider\" cannot be used together.",
)]
#[case::jwt_secret_with_jwt_jwks_uri(
    php_array!["url" => URL, "jwt" => php_array!["secret" => "!ChangeMe!", "jwks_uri" => JWKS]],
    "mercure.hubs.default.jwt",
    "\"jwt.secret\" and \"jwt.jwks_uri\" cannot be used together.",
)]
#[case::jwt_jwks_uri_on_a_0_x_hub(
    php_array!["url" => URL, "jwt" => php_array!["jwks_uri" => JWKS], "protocol_version" => "0.x"],
    "mercure.hubs.default",
    "\"jwt.jwks_uri\" requires \"protocol_version: 1.0\", as it is only supported by WebTokenFactory.",
)]
#[case::nothing_to_sign_with_in_publisher(
    php_array!["url" => URL, "publisher" => php_array!["topics" => PhpArray::list([Value::from("*")])]],
    "mercure.hubs.default.publisher",
    "You must specify at least one of \"publisher.value\", \"publisher.provider\", \"publisher.factory\", \"publisher.secret\", and \"publisher.jwks_uri\".",
)]
#[case::publisher_value_with_publisher_provider(
    php_array!["url" => URL, "publisher" => php_array!["value" => "!ChangeMe!", "provider" => "app.provider"]],
    "mercure.hubs.default.publisher",
    "\"publisher.value\" and \"publisher.provider\" cannot be used together.",
)]
#[case::publisher_secret_with_publisher_jwks_uri(
    php_array!["url" => URL, "publisher" => php_array!["secret" => "!ChangeMe!", "jwks_uri" => JWKS]],
    "mercure.hubs.default.publisher",
    "\"publisher.secret\" and \"publisher.jwks_uri\" cannot be used together.",
)]
#[case::publisher_jwks_uri_on_a_0_x_hub(
    php_array!["url" => URL, "publisher" => php_array!["jwks_uri" => JWKS], "protocol_version" => "0.x"],
    "mercure.hubs.default",
    "\"publisher.jwks_uri\" requires \"protocol_version: 1.0\", as it is only supported by WebTokenFactory.",
)]
#[case::nothing_to_sign_with_in_subscriber(
    php_array!["subscriber" => php_array!["passphrase" => "foo"]],
    "mercure.hubs.default.subscriber",
    "You must specify at least one of \"subscriber.factory\", \"subscriber.secret\", and \"subscriber.jwks_uri\".",
)]
#[case::subscriber_secret_with_subscriber_jwks_uri(
    php_array!["subscriber" => php_array!["secret" => "!ChangeMe!", "jwks_uri" => JWKS]],
    "mercure.hubs.default.subscriber",
    "\"subscriber.secret\" and \"subscriber.jwks_uri\" cannot be used together.",
)]
#[case::subscriber_jwks_uri_on_a_0_x_hub(
    php_array!["subscriber" => php_array!["jwks_uri" => JWKS], "protocol_version" => "0.x"],
    "mercure.hubs.default",
    "\"subscriber.jwks_uri\" requires \"protocol_version: 1.0\", as it is only supported by WebTokenFactory.",
)]
fn testInvalidHub(#[case] hub: PhpArray, #[case] path: &str, #[case] message: &str) {
    assert_invalid(
        php_array!["hubs" => php_array!["default" => hub]],
        path,
        message,
    );
}

#[test]
fn testJwtAndJwtProviderAreMutuallyExclusive() {
    assert_invalid(
        php_array!["hubs" => php_array![
            "default" => php_array![
                "url" => URL,
                "jwt" => "!ChangeMe!",
                "jwt_provider" => "app.provider",
            ],
        ]],
        "mercure.hubs.default",
        "\"jwt\" and \"jwt_provider\" cannot be used together.",
    );
}
