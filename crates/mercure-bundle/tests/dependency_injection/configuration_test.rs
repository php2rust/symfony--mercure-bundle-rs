//! Port of tests/DependencyInjection/ConfigurationTest.php.
//!
//! Upstream: symfony/mercure-bundle tests/DependencyInjection/ConfigurationTest.php

use mercure::ProtocolVersion;
use mercure_bundle::dependency_injection::configuration::Configuration;
use mercure_bundle::protocol_version::case;
use php_value::{PhpArray, Value, php_array};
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

#[test]
fn testJwksUriRejectedWithoutProtocolVersion10() {
    let error = process(hub(&php_array![
        "jwt" => php_array!["jwks_uri" => "https://example.com/jwks.json"],
        "protocol_version" => "0.x",
    ]))
    .unwrap_err();

    assert!(error.class().is_invalid_configuration());
    // /jwt\.jwks_uri.*protocol_version: 1\.0/
    let message = String::from_utf8_lossy(error.get_message()).into_owned();
    let at = message.find("jwt.jwks_uri").unwrap();
    assert!(message[at..].contains("protocol_version: 1.0"), "{message}");
}

#[test]
fn testJwksUriAndSecretAreMutuallyExclusive() {
    let error = process(hub(&php_array![
        "jwt" => php_array!["secret" => "!ChangeMe!", "jwks_uri" => "https://example.com/jwks.json"],
        "protocol_version" => "1.0",
    ]))
    .unwrap_err();

    assert!(error.class().is_invalid_configuration());
    // /jwt\.secret.*jwt\.jwks_uri/
    let message = String::from_utf8_lossy(error.get_message()).into_owned();
    let at = message.find("jwt.secret").unwrap();
    assert!(message[at..].contains("jwt.jwks_uri"), "{message}");
}
