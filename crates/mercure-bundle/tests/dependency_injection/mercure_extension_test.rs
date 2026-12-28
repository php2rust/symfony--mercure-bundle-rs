//! Port of tests/DependencyInjection/MercureExtensionTest.php.
//!
//! `assertTrue(class_exists(Key\InMemory::class))`: the lcobucci/jwt
//! stand-in of symfony--mercure-rs is always there, so no test is
//! skipped.
//!
//! Upstream: symfony/mercure-bundle tests/DependencyInjection/MercureExtensionTest.php

use hmac::{Hmac, KeyInit, Mac};
use mercure::hub_interface::HubInterface;
use mercure::{Grant, ProtocolVersion};
use mercure_bundle::classes::{
    GRANT, LCOBUCCI_FACTORY, REMOTE_HUB_INTERFACE, STATIC_TOKEN_PROVIDER, WEB_TOKEN_FACTORY,
};
use mercure_bundle::dependency_injection::mercure_extension::MercureExtension;
use mercure_bundle::event_listener::clear_subscriber_cookie_on_logout_listener::CLASS as CLEAR_COOKIE_LISTENER;
use mercure_bundle::hub_factory::CLASS as HUB_FACTORY;
use mercure_bundle::protocol_version::case;
use php2rs_compatibility_tools::value::{PhpArray, Value, base64, php_array};
use rstest::rstest;
use sha2::Sha256;
use symfony_dependency_injection::definition::Definition;
use symfony_dependency_injection::reference::Reference;
use symfony_dependency_injection::{ContainerBuilder, InvalidBehavior};
use symfony_security_http::event::LogoutEvent;

use crate::support::{
    argument, audience, compiled_registry, container, has_alias, load, load_into,
};

/// The JWT upstream's tests configure.
const JWT: &str =
    "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.e30.HB0k08BaV8KlLZ3EafCRlTDGbkd9qdznCzJQ_l8ELTU";

/// `'Symfony\Component\Mercure\HubInterface $'.$name` and its siblings.
fn alias(interface: &str, name: &str) -> String {
    format!("Symfony\\Component\\Mercure\\{interface} ${name}")
}

/// `$container->getDefinition($id)->getClass()`.
fn class(container: &ContainerBuilder, id: &str) -> Option<String> {
    container.get_definition(id).unwrap().class()
}

/// `$container->getDefinition($id)->getFactory()`.
fn factory(container: &ContainerBuilder, id: &str) -> Value {
    container.get_definition(id).unwrap().factory()
}

/// `[$class, $method]`.
fn callable(class: &str, method: &str) -> Value {
    Value::Array(PhpArray::list([Value::from(class), Value::from(method)]))
}

/// `(string) $reference`.
fn reference_id(value: &Value) -> String {
    Reference::from_value(value).unwrap().id().to_owned()
}

/// The class and arguments of each inline definition of a list.
fn definitions(value: &Value) -> Vec<(Option<String>, PhpArray)> {
    value
        .as_array()
        .unwrap()
        .values()
        .map(|d| {
            let definition = Definition::from_value(d).unwrap();
            (definition.class(), definition.arguments())
        })
        .collect()
}

/// `new Definition(Grant::class, [[$action], $topics])`.
fn grant(action: &str, topics: PhpArray) -> (Option<String>, PhpArray) {
    (
        Some(GRANT.to_owned()),
        PhpArray::list([
            Value::Array(PhpArray::list([Value::from(action)])),
            Value::Array(topics),
        ]),
    )
}

/// A list of strings.
fn list(items: &[&str]) -> PhpArray {
    PhpArray::list(items.iter().map(|&i| Value::from(i)))
}

/// The three RFC 9068 claims upstream's tests set.
fn claims() -> PhpArray {
    php_array![
        "iss" => "https://example.com",
        "sub" => "https://example.com",
        "client_id" => "https://example.com",
    ]
}

/// The `$e->getMessage()` of a failed `load()`.
fn load_error(config: PhpArray, extension: &MercureExtension) -> (String, String) {
    let mut container = container(&php_array!["kernel.debug" => false]);
    let error = load_into(extension, config, &mut container).unwrap_err();
    (error.class(), error.message())
}

/// `InvalidConfigurationException`.
const INVALID_CONFIGURATION: &str =
    "Symfony\\Component\\Config\\Definition\\Exception\\InvalidConfigurationException";

#[test]
fn testExtensionMinimum() {
    let container = load(
        php_array!["hubs" => php_array![
            "default" => php_array!["url" => "https://demo.mercure.rocks/hub", "jwt" => JWT],
        ]],
        false,
    );

    assert!(container.has_definition("mercure.hub.default")); // Hub instance
    assert!(!container.has_definition("mercure.hub.default.publisher"));
    assert!(!container.has_definition("mercure.hub.default.jwt_provider"));
    assert!(container.has_definition("mercure.hub.default.jwt.provider"));
    assert_eq!(
        argument(&container, "mercure.hub.default", 0),
        Value::from("https://demo.mercure.rocks/hub")
    );
    assert_eq!(
        argument(&container, "mercure.hub.default.jwt.provider", 0),
        Value::from(JWT)
    );
    assert!(argument(&container, "mercure.hub.default", 6).identical(&case(ProtocolVersion::V1)));
    assert!(argument(&container, "mercure.hub.default", 5).is_null());

    assert!(has_alias(&container, &alias("HubInterface", "default")));
    assert!(has_alias(
        &container,
        &alias("RemoteHubInterface", "default")
    ));
    assert!(!has_alias(
        &container,
        &alias("PublisherInterface", "default")
    ));
    assert!(has_alias(
        &container,
        &alias("Jwt\\TokenProviderInterface", "default")
    ));

    assert!(has_alias(&container, &alias("HubInterface", "defaultHub")));
    assert!(has_alias(
        &container,
        &alias("RemoteHubInterface", "defaultHub")
    ));
    assert!(!has_alias(
        &container,
        &alias("PublisherInterface", "defaultPublisher")
    ));
    assert!(has_alias(
        &container,
        &alias("Jwt\\TokenProviderInterface", "defaultProvider")
    ));

    assert!(has_alias(
        &container,
        &alias("Jwt\\TokenProviderInterface", "defaultTokenProvider")
    ));
    assert!(!has_alias(
        &container,
        &alias("Jwt\\TokenFactoryInterface", "defaultTokenFactory")
    ));
    assert!(!container.has_alias("Symfony\\Component\\Mercure\\PublisherInterface"));
    assert!(!container.has_alias("Symfony\\Component\\Mercure\\Publisher"));
}

/// The aliases of a hub with a token provider and, when `factory`, a
/// token factory.
fn assert_hub_aliases(container: &ContainerBuilder, name: &str, factory: bool) {
    assert!(has_alias(container, &alias("HubInterface", name)));
    assert!(!has_alias(container, &alias("PublisherInterface", name)));
    assert!(has_alias(
        container,
        &alias("Jwt\\TokenProviderInterface", name)
    ));
    assert_eq!(
        has_alias(container, &alias("Jwt\\TokenFactoryInterface", name)),
        factory
    );

    assert!(has_alias(
        container,
        &alias("HubInterface", &format!("{name}Hub"))
    ));
    assert!(!has_alias(
        container,
        &alias("PublisherInterface", &format!("{name}Publisher"))
    ));
    assert!(has_alias(
        container,
        &alias("Jwt\\TokenProviderInterface", &format!("{name}Provider"))
    ));
    assert_eq!(
        has_alias(
            container,
            &alias("Jwt\\TokenFactoryInterface", &format!("{name}Factory"))
        ),
        factory
    );

    assert!(has_alias(
        container,
        &alias(
            "Jwt\\TokenProviderInterface",
            &format!("{name}TokenProvider")
        )
    ));
    assert_eq!(
        has_alias(
            container,
            &alias("Jwt\\TokenFactoryInterface", &format!("{name}TokenFactory"))
        ),
        factory
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one upstream test method, kept whole"
)]
fn testExtension() {
    let managed_publish = list(&["*"]);
    let container = load(
        php_array![
            "default_hub" => "managed",
            "hubs" => php_array![
                "demo" => php_array![
                    "url" => "https://demo.mercure.rocks/hub",
                    "public_url" => "https://example.com/.well-known/mercure",
                    "jwt" => php_array!["value" => JWT],
                ],
                "managed" => php_array![
                    "url" => "https://demo.mercure.rocks/managed",
                    "jwt" => php_array![
                        "secret" => "!ChangeMe!",
                        "publish" => managed_publish.clone(),
                        "subscribe" => "https://example.com/book/1.jsonld",
                    ],
                    "protocol_version" => "0.x",
                ],
                "managed2" => php_array![
                    "url" => "https://demo.mercure.rocks/managed",
                    "jwt" => php_array![
                        "secret" => "!ChangeMe!",
                        "algorithm" => "rsa.sha512",
                        "passphrase" => "test",
                        "publish" => managed_publish.clone(),
                        "subscribe" => "https://example.com/book/1.jsonld",
                    ],
                    "protocol_version" => "0.x",
                ],
            ],
        ],
        false,
    );

    assert!(container.has_definition("mercure.hub.managed")); // Hub instance
    assert!(!container.has_definition("mercure.hub.managed.publisher"));
    assert!(container.has_definition("mercure.hub.managed.jwt.provider"));
    assert!(container.has_definition("mercure.hub.managed.jwt.factory"));
    assert_eq!(
        class(&container, "mercure.hub.managed.jwt.factory").as_deref(),
        Some(LCOBUCCI_FACTORY)
    );
    assert_eq!(
        argument(&container, "mercure.hub.managed", 0),
        Value::from("https://demo.mercure.rocks/managed")
    );
    assert_eq!(
        argument(&container, "mercure.hub.managed.jwt.factory", 0),
        Value::from("!ChangeMe!")
    );
    assert!(
        argument(&container, "mercure.hub.managed", 6).identical(&case(ProtocolVersion::Legacy))
    );
    assert!(argument(&container, "mercure.hub.managed", 5).is_null());
    assert_eq!(
        definitions(&argument(&container, "mercure.hub.managed.jwt.provider", 1)),
        vec![
            grant("publish", managed_publish.clone()),
            grant("subscribe", list(&["https://example.com/book/1.jsonld"])),
        ]
    );
    assert_hub_aliases(&container, "managed", true);

    assert!(container.has_definition("mercure.hub.managed2")); // Hub instance
    assert!(!container.has_definition("mercure.hub.managed2.publisher"));
    assert!(container.has_definition("mercure.hub.managed2.jwt.provider"));
    assert!(container.has_definition("mercure.hub.managed2.jwt.factory"));
    assert_eq!(
        argument(&container, "mercure.hub.managed2", 0),
        Value::from("https://demo.mercure.rocks/managed")
    );
    assert_eq!(
        argument(&container, "mercure.hub.managed2.jwt.factory", 0),
        Value::from("!ChangeMe!")
    );
    assert_eq!(
        argument(&container, "mercure.hub.managed2.jwt.factory", 1),
        Value::from("rsa.sha512")
    );
    assert_eq!(
        argument(&container, "mercure.hub.managed2.jwt.factory", 3),
        Value::from("test")
    );
    assert_eq!(
        definitions(&argument(
            &container,
            "mercure.hub.managed2.jwt.provider",
            1
        )),
        vec![
            grant("publish", managed_publish),
            grant("subscribe", list(&["https://example.com/book/1.jsonld"])),
        ]
    );
    assert!(
        argument(&container, "mercure.hub.managed2", 6).identical(&case(ProtocolVersion::Legacy))
    );
    assert!(argument(&container, "mercure.hub.managed2", 5).is_null());
    assert_hub_aliases(&container, "managed2", true);

    assert!(container.has_definition("mercure.hub.demo")); // Hub instance
    assert!(!container.has_definition("mercure.hub.demo.publisher"));
    assert!(container.has_definition("mercure.hub.demo.jwt.provider"));
    assert!(!container.has_definition("mercure.hub.demo.jwt.factory"));
    assert_eq!(
        argument(&container, "mercure.hub.demo", 0),
        Value::from("https://demo.mercure.rocks/hub")
    );
    assert_eq!(
        argument(&container, "mercure.hub.demo", 3),
        Value::from("https://example.com/.well-known/mercure")
    );
    assert_eq!(
        argument(&container, "mercure.hub.demo.jwt.provider", 0),
        Value::from(JWT)
    );
    assert!(argument(&container, "mercure.hub.demo", 6).identical(&case(ProtocolVersion::V1)));
    assert!(argument(&container, "mercure.hub.demo", 5).is_null());
    assert_hub_aliases(&container, "demo", false);
}

#[test]
fn testNamedHubsShorthandConfig() {
    let container = load(
        php_array!["hubs" => PhpArray::list([
            Value::Array(php_array![
                "name" => "default",
                "url" => "https://demo.mercure.rocks/hub",
                "jwt" => JWT,
            ]),
            Value::Array(php_array![
                "name" => "managed",
                "url" => "https://demo.mercure.rocks/managed",
                "jwt" => JWT,
            ]),
        ])],
        false,
    );

    assert!(!container.has_definition("mercure.hub.default.jwt_provider"));
    assert!(!container.has_definition("mercure.hub.default.publisher"));
    assert!(container.has_definition("mercure.hub.default.jwt.provider"));
    assert_eq!(
        argument(&container, "mercure.hub.default", 0),
        Value::from("https://demo.mercure.rocks/hub")
    );
    assert_eq!(
        argument(&container, "mercure.hub.default.jwt.provider", 0),
        Value::from(JWT)
    );
    assert!(!has_alias(
        &container,
        &alias("PublisherInterface", "defaultPublisher")
    ));
    assert!(!has_alias(
        &container,
        &alias("PublisherInterface", "managedPublisher")
    ));

    let (registry, _container) = compiled_registry(container);

    let url = |hub: &dyn HubInterface| hub.as_remote().unwrap().url().unwrap();
    assert_eq!(
        url(&*registry.hub(None).unwrap()),
        "https://demo.mercure.rocks/hub"
    );
    assert_eq!(
        url(&*registry.hub(Some("default")).unwrap()),
        "https://demo.mercure.rocks/hub"
    );
    assert_eq!(
        url(&*registry.hub(Some("managed")).unwrap()),
        "https://demo.mercure.rocks/managed"
    );
    assert_eq!(
        registry.hub(None).unwrap().protocol_version(),
        ProtocolVersion::V1
    );
    assert_eq!(
        registry.hub(None).unwrap().cookie_name(),
        "__Secure-mercure_access_token"
    );
}

#[test]
fn testProfilerRegistersTraceableHubOnly() {
    let container = load(
        php_array!["hubs" => php_array![
            "default" => php_array!["url" => "https://demo.mercure.rocks/hub", "jwt" => JWT],
        ]],
        true,
    );

    assert!(container.has_definition("mercure.hub.default.traceable"));
    assert_eq!(
        container
            .get_definition("mercure.hub.default.traceable")
            .unwrap()
            .tag("kernel.reset"),
        PhpArray::list([Value::Array(php_array!["method" => "reset"])])
    );
    assert!(!container.has_definition("mercure.hub.default.publisher"));
    assert!(!container.has_definition("mercure.hub.default.publisher.traceable"));
    assert!(container.has_definition("data_collector.mercure"));
}

#[test]
fn testUndefinedDefaultHubThrows() {
    let (class, message) = load_error(
        php_array![
            "default_hub" => "missing",
            "hubs" => php_array![
                "default" => php_array!["url" => "https://demo.mercure.rocks/hub", "jwt" => JWT],
                "other" => php_array!["url" => "https://other.mercure.rocks/hub", "jwt" => JWT],
            ],
        ],
        &MercureExtension::default(),
    );

    assert_eq!(class, INVALID_CONFIGURATION);
    assert_eq!(
        message,
        "The \"mercure.default_hub\" option refers to the \"missing\" hub, which is not defined. Defined hubs: \"default\", \"other\"."
    );
}

#[test]
fn testExtensionBuiltin() {
    let container = load(
        php_array!["hubs" => PhpArray::list([Value::Array(php_array![
            "name" => "default",
            "public_url" => "https://demo.mercure.rocks/hub",
        ])])],
        false,
    );

    assert_eq!(
        factory(&container, "mercure.hub.default"),
        callable(HUB_FACTORY, "create")
    );
    assert!(argument(&container, "mercure.hub.default", 0).is_null());
    assert!(argument(&container, "mercure.hub.default", 1).is_null());
    assert!(argument(&container, "mercure.hub.default", 2).is_null());
    assert_eq!(
        argument(&container, "mercure.hub.default", 3),
        Value::from("https://demo.mercure.rocks/hub")
    );
    assert!(argument(&container, "mercure.hub.default", 6).identical(&case(ProtocolVersion::V1)));

    // a built-in hub is autowirable too, which it was not while it was
    // registered under a class of its own only when the extension guessed
    // it at build time
    assert!(has_alias(&container, &alias("HubInterface", "default")));
    assert!(has_alias(&container, &alias("HubInterface", "defaultHub")));
    assert!(!container.has_alias(REMOTE_HUB_INTERFACE));
    assert!(!has_alias(
        &container,
        &alias("RemoteHubInterface", "default")
    ));
}

/// The report in #120: the recipe's `%env(default::MERCURE_URL)%`
/// resolves to null under Docker Compose, which used to reach
/// `Hub::__construct()` and fail on its string $url.
#[test]
fn testExtensionBuiltinThroughAnEmptyUrlEnvironmentVariable() {
    let container = load(
        php_array!["hubs" => php_array![
            "default" => php_array![
                "url" => Value::Null,
                "public_url" => "https://demo.mercure.rocks/hub",
            ],
        ]],
        false,
    );

    assert_eq!(
        factory(&container, "mercure.hub.default"),
        callable(HUB_FACTORY, "create")
    );
    assert!(argument(&container, "mercure.hub.default", 0).is_null());
}

#[test]
fn testEmptyUrlDoesNotAliasRemoteHubInterface() {
    let container = load(
        php_array!["hubs" => php_array![
            "default" => php_array![
                "url" => "",
                "public_url" => "https://demo.mercure.rocks/hub",
                "jwt" => JWT,
            ],
        ]],
        false,
    );

    assert!(has_alias(&container, &alias("HubInterface", "default")));
    assert!(!container.has_alias(REMOTE_HUB_INTERFACE));
    assert!(!has_alias(
        &container,
        &alias("RemoteHubInterface", "default")
    ));
}

#[test]
fn testExtensionProtocolVersion10() {
    let container = load(
        php_array!["hubs" => php_array![
            "default" => php_array![
                "url" => "https://demo.mercure.rocks/hub",
                "jwt" => JWT,
                "protocol_version" => "1.0",
                "cookie_name" => "custom_cookie",
            ],
        ]],
        false,
    );

    assert!(argument(&container, "mercure.hub.default", 6).identical(&case(ProtocolVersion::V1)));
    assert_eq!(
        argument(&container, "mercure.hub.default", 5),
        Value::from("custom_cookie")
    );
}

#[test]
fn testExtensionWithCustomHttpClient() {
    let container = load(
        php_array!["hubs" => php_array![
            "default" => php_array![
                "url" => "https://demo.mercure.rocks/hub",
                "jwt" => JWT,
                "http_client" => "app.mercure_http_client",
            ],
        ]],
        false,
    );

    let http_client = argument(&container, "mercure.hub.default", 4);
    let reference = Reference::from_value(&http_client).unwrap();
    assert_eq!(reference.id(), "app.mercure_http_client");
    assert_eq!(reference.invalid_behavior(), InvalidBehavior::Exception);
}

#[test]
fn testExtensionDefaultsToGlobalHttpClient() {
    let container = load(
        php_array!["hubs" => php_array![
            "default" => php_array!["url" => "https://demo.mercure.rocks/hub", "jwt" => JWT],
        ]],
        false,
    );

    let http_client = argument(&container, "mercure.hub.default", 4);
    let reference = Reference::from_value(&http_client).unwrap();
    assert_eq!(reference.id(), "http_client");
    assert_eq!(reference.invalid_behavior(), InvalidBehavior::Ignore);
}

#[test]
fn testDebugModeDefaultsToPrefixLessCookieName() {
    let container = load(
        php_array!["hubs" => php_array![
            "default" => php_array!["url" => "https://demo.mercure.rocks/hub", "jwt" => JWT],
            "custom" => php_array![
                "url" => "https://demo.mercure.rocks/hub",
                "jwt" => JWT,
                "cookie_name" => "__Secure-custom",
            ],
            "legacy" => php_array![
                "url" => "https://demo.mercure.rocks/hub",
                "jwt" => JWT,
                "protocol_version" => "0.x",
            ],
        ]],
        true,
    );

    assert_eq!(
        argument(&container, "mercure.hub.default", 5),
        Value::from("mercure_access_token")
    );
    assert_eq!(
        argument(&container, "mercure.hub.custom", 5),
        Value::from("__Secure-custom")
    );
    assert!(argument(&container, "mercure.hub.legacy", 5).is_null());
}

#[test]
fn testLegacyHubUsesLcobucciFactoryWithLegacyProtocolVersion() {
    let container = load(
        php_array!["hubs" => php_array![
            "default" => php_array![
                "url" => "https://demo.mercure.rocks/hub",
                "jwt" => php_array!["secret" => "!ChangeMe!"],
                "protocol_version" => "0.x",
            ],
        ]],
        false,
    );

    let id = "mercure.hub.default.jwt.factory";
    assert_eq!(class(&container, id).as_deref(), Some(LCOBUCCI_FACTORY));
    assert_eq!(argument(&container, id, 0), Value::from("!ChangeMe!"));
    assert!(argument(&container, id, 2).is_null());
    assert!(argument(&container, id, 4).identical(&case(ProtocolVersion::Legacy)));
}

#[test]
fn testV1HubUsesLcobucciFactoryWithV1ProtocolVersion() {
    let container = load(
        php_array!["hubs" => php_array![
            "default" => php_array![
                "url" => "https://demo.mercure.rocks/hub",
                "jwt" => php_array!["secret" => "!ChangeMe!", "claims" => claims()],
                "protocol_version" => "1.0",
            ],
        ]],
        false,
    );

    let id = "mercure.hub.default.jwt.factory";
    assert_eq!(class(&container, id).as_deref(), Some(LCOBUCCI_FACTORY));
    assert_eq!(argument(&container, id, 0), Value::from("!ChangeMe!"));
    // an RFC 9068 access token without an "exp" claim gets rejected by a
    // resource server; unlike the legacy claim, protocol 1.0 must not
    // leave this factory's default lifetime as "unset".
    assert_eq!(argument(&container, id, 2), Value::Int(0));
    assert!(argument(&container, id, 4).identical(&case(ProtocolVersion::V1)));
}

#[test]
fn testV1HubWithSecretButWithoutRequiredClaimsFailsAtCompileTime() {
    let (class, message) = load_error(
        php_array!["hubs" => php_array![
            "default" => php_array![
                "url" => "https://demo.mercure.rocks/hub",
                "jwt" => php_array![
                    "secret" => "!ChangeMe!",
                    "claims" => php_array!["iss" => "https://example.com"],
                ],
                "protocol_version" => "1.0",
            ],
        ]],
        &MercureExtension::default(),
    );

    assert_eq!(class, INVALID_CONFIGURATION);
    assert!(message.contains(
        "The \"mercure.hubs.default.jwt.claims\" option must define the \"sub\", \"client_id\" claim(s)"
    ));
}

#[test]
fn testLegacyHubWithoutClaimsIsNotWrappedInDefaultClaims() {
    let container = load(
        php_array!["hubs" => php_array![
            "default" => php_array![
                "url" => "https://demo.mercure.rocks/hub",
                "jwt" => php_array!["secret" => "!ChangeMe!"],
                "protocol_version" => "0.x",
            ],
        ]],
        false,
    );

    // a 0.x hub without "jwt.claims" must keep minting byte-identical
    // legacy tokens: no DefaultClaimsTokenFactory wrapper, no
    // auto-derived "aud" claim
    assert!(!container.has_definition("mercure.hub.default.jwt.factory.default_claims"));
}

#[test]
fn testLegacyHubWithExplicitClaimsIsWrappedWithoutAudDefault() {
    let container = load(
        php_array!["hubs" => php_array![
            "default" => php_array![
                "url" => "https://demo.mercure.rocks/hub",
                "jwt" => php_array![
                    "secret" => "!ChangeMe!",
                    "claims" => php_array!["iss" => "https://example.com"],
                ],
                "protocol_version" => "0.x",
            ],
        ]],
        false,
    );

    // explicitly configured claims are honored on a 0.x hub, but the
    // "aud" default stays protocol 1.0 only: the legacy protocol has no
    // audience expectation
    assert_eq!(
        argument(
            &container,
            "mercure.hub.default.jwt.factory.default_claims",
            1
        ),
        Value::Array(php_array!["iss" => "https://example.com"])
    );
}

#[test]
fn testV1HubUsesWebTokenFactoryFromJwksUriWhenConfigured() {
    let mut container = container(&php_array!["kernel.debug" => false]);
    load_into(
        &MercureExtension::new(Some(true)),
        php_array!["hubs" => php_array![
            "default" => php_array![
                "url" => "https://demo.mercure.rocks/hub",
                "jwt" => php_array![
                    "jwks_uri" => "https://example.com/jwks.json",
                    "key_id" => "key1",
                    "claims" => claims(),
                ],
                "protocol_version" => "1.0",
            ],
        ]],
        &mut container,
    )
    .unwrap();

    let id = "mercure.hub.default.jwt.factory";
    assert_eq!(class(&container, id).as_deref(), Some(WEB_TOKEN_FACTORY));
    assert_eq!(
        factory(&container, id),
        callable(WEB_TOKEN_FACTORY, "fromJwksUri")
    );
    assert_eq!(
        argument(&container, id, "$jwksUri"),
        Value::from("https://example.com/jwks.json")
    );
    assert_eq!(argument(&container, id, "$keyId"), Value::from("key1"));
    assert_eq!(argument(&container, id, "$jwtLifetime"), Value::Int(0));
    // WebTokenFactory names algorithms by their JWA name, LcobucciFactory
    // does not
    assert_eq!(argument(&container, id, "$algorithm"), Value::from("HS256"));
}

#[test]
fn testSecretHubDefaultsToTheLcobucciAlgorithmName() {
    let container = load(
        php_array!["hubs" => php_array![
            "default" => php_array![
                "url" => "https://demo.mercure.rocks/hub",
                "jwt" => php_array!["secret" => "!ChangeMe!", "claims" => claims()],
            ],
        ]],
        false,
    );

    assert_eq!(
        argument(&container, "mercure.hub.default.jwt.factory", 1),
        Value::from("hmac.sha256")
    );
}

#[test]
fn testJwksUriWithoutWebTokenLibraryThrows() {
    let (class, message) = load_error(
        php_array!["hubs" => php_array![
            "default" => php_array![
                "url" => "https://demo.mercure.rocks/hub",
                "jwt" => php_array![
                    "jwks_uri" => "https://example.com/jwks.json",
                    "claims" => claims(),
                ],
                "protocol_version" => "1.0",
            ],
        ]],
        &MercureExtension::new(Some(false)),
    );

    assert_eq!(class, "LogicException");
    assert!(message.contains("web-token/jwt-library"));
}

/// The V1 hub with a secret and the RFC 9068 claims of the end-to-end
/// tests.
fn v1_hub(url: &str, public_url: Option<&str>) -> PhpArray {
    let mut hub = php_array![
        "url" => url,
        "jwt" => php_array![
            "secret" => "!ChangeMe!ChangeMe!ChangeMe!ChangeMe!",
            "claims" => claims(),
        ],
        "protocol_version" => "1.0",
    ];
    if let Some(public_url) = public_url {
        hub.insert("public_url", Value::from(public_url));
    }
    php_array!["hubs" => php_array!["default" => hub]]
}

/// `/^[\w-]+\.[\w-]+\.[\w-]+$/`.
fn is_compact_jwt(jwt: &str) -> bool {
    let parts: Vec<&str> = jwt.split('.').collect();
    parts.len() == 3
        && parts.iter().all(|part| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        })
}

#[test]
fn testV1HubWithSecretAndClaimsMintsATokenEndToEnd() {
    let container = load(v1_hub("https://demo.mercure.rocks/hub", None), false);

    let (registry, _container) = compiled_registry(container);

    // The whole point of this test: FactoryTokenProvider must actually
    // forward the "claims" (plus the auto-derived "aud") down to
    // LcobucciFactory, or this throws.
    let jwt = registry
        .hub(None)
        .unwrap()
        .provider_method()
        .unwrap()
        .unwrap()
        .get_jwt()
        .unwrap();

    assert!(is_compact_jwt(&jwt), "{jwt}");
}

#[test]
fn testV1HubDefaultsAudienceToTheHubUrl() {
    let container = load(v1_hub("https://demo.mercure.rocks/hub", None), false);

    let mut expected = claims();
    expected.insert("aud", Value::from("https://demo.mercure.rocks/hub"));
    assert_eq!(
        argument(
            &container,
            "mercure.hub.default.jwt.factory.default_claims",
            1
        ),
        Value::Array(expected)
    );
}

#[test]
fn testV1HubPublisherAudienceIncludesTheHubUrl() {
    let container = load(
        v1_hub(
            "http://mercure/.well-known/mercure",
            Some("https://example.com/.well-known/mercure"),
        ),
        false,
    );
    let (registry, _container) = compiled_registry(container);

    let hub = registry.hub(None).unwrap();

    assert_eq!(
        audience(&hub.provider_method().unwrap().unwrap().get_jwt().unwrap()),
        serde_json::json!([
            "http://mercure/.well-known/mercure",
            "https://example.com/.well-known/mercure"
        ])
    );
    assert_eq!(
        audience(
            &hub.factory()
                .unwrap()
                .create(&[], &PhpArray::new())
                .unwrap()
        ),
        serde_json::json!("https://example.com/.well-known/mercure")
    );
}

#[rstest]
#[case::shared_factory("!ChangeMe!ChangeMe!ChangeMe!ChangeMe!")]
#[case::separate_factories("!Subscriber!Subscriber!Subscriber!")]
fn testV1SplitPublisherSubscriberAudiences(#[case] subscriber_secret: &str) {
    let container = load(
        php_array!["hubs" => php_array![
            "default" => php_array![
                "url" => "http://mercure/.well-known/mercure",
                "public_url" => "https://example.com/.well-known/mercure",
                "protocol_version" => "1.0",
                "publisher" => php_array![
                    "secret" => "!ChangeMe!ChangeMe!ChangeMe!ChangeMe!",
                    "claims" => claims(),
                    "topics" => list(&["*"]),
                ],
                "subscriber" => php_array!["secret" => subscriber_secret, "claims" => claims()],
            ],
        ]],
        false,
    );
    let (registry, _container) = compiled_registry(container);

    let hub = registry.hub(None).unwrap();

    assert_eq!(
        audience(&hub.provider_method().unwrap().unwrap().get_jwt().unwrap()),
        serde_json::json!([
            "http://mercure/.well-known/mercure",
            "https://example.com/.well-known/mercure"
        ])
    );
    assert_eq!(
        audience(
            &hub.factory()
                .unwrap()
                .create(&[], &PhpArray::new())
                .unwrap()
        ),
        serde_json::json!("https://example.com/.well-known/mercure")
    );
}

#[test]
fn testV1PublisherKeepsAnExplicitAudience() {
    let mut publisher_claims = claims();
    publisher_claims.insert("aud", Value::from("https://example.com/hub"));
    let container = load(
        php_array!["hubs" => php_array![
            "default" => php_array![
                "url" => "http://mercure/.well-known/mercure",
                "protocol_version" => "1.0",
                "publisher" => php_array![
                    "secret" => "!ChangeMe!ChangeMe!ChangeMe!ChangeMe!",
                    "claims" => publisher_claims,
                ],
                "subscriber" => php_array![
                    "secret" => "!ChangeMe!ChangeMe!ChangeMe!ChangeMe!",
                    "claims" => claims(),
                ],
            ],
        ]],
        false,
    );

    assert!(factory(&container, "mercure.hub.default.jwt.provider").is_null());
}

#[test]
fn testV1HubPublisherKeepsAnExplicitAudience() {
    let mut jwt_claims = claims();
    jwt_claims.insert("aud", Value::from("https://example.com/hub"));
    let container = load(
        php_array!["hubs" => php_array![
            "default" => php_array![
                "url" => "http://mercure/.well-known/mercure",
                "jwt" => php_array![
                    "secret" => "!ChangeMe!ChangeMe!ChangeMe!ChangeMe!",
                    "claims" => jwt_claims,
                ],
                "protocol_version" => "1.0",
            ],
        ]],
        false,
    );

    assert!(factory(&container, "mercure.hub.default.jwt.provider").is_null());
}

#[test]
fn testLegacyHubPublisherHasNoAudience() {
    let container = load(
        php_array!["hubs" => php_array![
            "default" => php_array![
                "url" => "http://mercure/.well-known/mercure",
                "jwt" => php_array!["secret" => "!ChangeMe!ChangeMe!ChangeMe!ChangeMe!"],
                "protocol_version" => "0.x",
            ],
        ]],
        false,
    );

    assert!(factory(&container, "mercure.hub.default.jwt.provider").is_null());
}

#[test]
fn testV1HubFactoryIncludesDefaultClaimsForDirectCallers() {
    let container = load(v1_hub("https://demo.mercure.rocks/hub", None), false);

    let (registry, _container) = compiled_registry(container);

    // HubInterface::getFactory() is what Authorization::createCookie() and
    // the Twig mercure() function call directly, bypassing
    // FactoryTokenProvider. Without the default claims baked into the
    // factory itself, this would throw for a missing
    // "iss"/"aud"/"sub"/"client_id".
    let jwt = registry
        .hub(None)
        .unwrap()
        .factory()
        .unwrap()
        .create(
            &[Grant::with_topics(
                &[Grant::ACTION_SUBSCRIBE],
                &["https://example.com/topic"],
            )],
            &PhpArray::new(),
        )
        .unwrap();

    assert!(is_compact_jwt(&jwt), "{jwt}");
}

#[test]
fn testExtensionWithSplitPublisherSubscriber() {
    let container = load(
        php_array!["hubs" => php_array![
            "default" => php_array![
                "url" => "https://demo.mercure.rocks/hub",
                "protocol_version" => "0.x",
                "publisher" => php_array!["secret" => "publisher-key", "topics" => list(&["*"])],
                "subscriber" => php_array!["secret" => "subscriber-key"],
            ],
        ]],
        false,
    );

    // Publisher factory is separate because secrets differ
    assert!(container.has_definition("mercure.hub.default.publisher.jwt.factory"));
    assert_eq!(
        argument(&container, "mercure.hub.default.publisher.jwt.factory", 0),
        Value::from("publisher-key")
    );

    // Subscriber factory is separate
    assert!(container.has_definition("mercure.hub.default.subscriber.jwt.factory"));
    assert_eq!(
        argument(&container, "mercure.hub.default.subscriber.jwt.factory", 0),
        Value::from("subscriber-key")
    );

    // No shared factory
    assert!(!container.has_definition("mercure.hub.default.jwt.factory"));

    // The publisher token only grants publishing
    assert!(container.has_definition("mercure.hub.default.jwt.provider"));
    assert_eq!(
        reference_id(&argument(&container, "mercure.hub.default.jwt.provider", 0)),
        ".lazy.mercure.hub.default.publisher.jwt.factory"
    );
    let grants = definitions(&argument(&container, "mercure.hub.default.jwt.provider", 1));
    assert_eq!(grants.len(), 2);
    assert_eq!(grants[0], grant(Grant::ACTION_PUBLISH, list(&["*"])));
    assert_eq!(grants[1], grant(Grant::ACTION_SUBSCRIBE, PhpArray::new()));

    // Subscriber tokens are signed with the subscriber key
    assert_eq!(
        reference_id(&argument(&container, "mercure.hub.default", 2)),
        ".lazy.mercure.hub.default.subscriber.jwt.factory"
    );

    // TokenFactory aliases exist (subscriber factory)
    assert!(has_alias(
        &container,
        &alias("Jwt\\TokenFactoryInterface", "default")
    ));
    assert!(has_alias(
        &container,
        &alias("Jwt\\TokenFactoryInterface", "defaultFactory")
    ));
    assert!(has_alias(
        &container,
        &alias("Jwt\\TokenFactoryInterface", "defaultTokenFactory")
    ));

    // TokenProvider aliases exist
    assert!(has_alias(
        &container,
        &alias("Jwt\\TokenProviderInterface", "default")
    ));
}

/// `rtrim(strtr(base64_encode(hash_hmac('sha256', "$header.$payload",
/// $key, true)), '+/', '-_'), '=') === $signature`.
fn verify(jwt: &str, key: &str) -> bool {
    let (signed, signature) = jwt.rsplit_once('.').unwrap();
    let mut mac = Hmac::<Sha256>::new_from_slice(key.as_bytes()).unwrap();
    mac.update(signed.as_bytes());
    let expected = base64::encode(&mac.finalize().into_bytes())
        .replace('+', "-")
        .replace('/', "_");
    expected.trim_end_matches('=') == signature
}

#[test]
fn testSplitPublisherAndSubscriberTokensAreSignedWithTheirOwnKey() {
    let publisher_key = "p".repeat(32);
    let subscriber_key = "s".repeat(32);
    let container = load(
        php_array!["hubs" => php_array![
            "default" => php_array![
                "url" => "https://demo.mercure.rocks/hub",
                "protocol_version" => "0.x",
                "publisher" => php_array![
                    "secret" => publisher_key.as_str(),
                    "topics" => list(&["*"]),
                ],
                "subscriber" => php_array!["secret" => subscriber_key.as_str()],
            ],
        ]],
        false,
    );
    let (registry, _container) = compiled_registry(container);

    let hub = registry.hub(None).unwrap();

    assert!(verify(
        &hub.provider_method().unwrap().unwrap().get_jwt().unwrap(),
        &publisher_key
    ));
    assert!(verify(
        &hub.factory()
            .unwrap()
            .create(
                &[Grant::with_topics(
                    &[Grant::ACTION_SUBSCRIBE],
                    &["https://example.com/topic"]
                )],
                &PhpArray::new(),
            )
            .unwrap(),
        &subscriber_key
    ));
}

#[test]
fn testExtensionPublisherOnlyNoSubscriber() {
    let container = load(
        php_array!["hubs" => php_array![
            "default" => php_array![
                "url" => "https://demo.mercure.rocks/hub",
                "publisher" => php_array!["value" => JWT],
            ],
        ]],
        false,
    );

    assert!(container.has_definition("mercure.hub.default"));
    assert!(container.has_definition("mercure.hub.default.jwt.provider"));
    assert_eq!(
        argument(&container, "mercure.hub.default.jwt.provider", 0),
        Value::from(JWT)
    );

    // No token factory aliases
    assert!(!has_alias(
        &container,
        &alias("Jwt\\TokenFactoryInterface", "default")
    ));
    assert!(!has_alias(
        &container,
        &alias("Jwt\\TokenFactoryInterface", "defaultTokenFactory")
    ));

    // Token provider aliases exist
    assert!(has_alias(
        &container,
        &alias("Jwt\\TokenProviderInterface", "default")
    ));
    assert!(has_alias(
        &container,
        &alias("Jwt\\TokenProviderInterface", "defaultProvider")
    ));
}

#[test]
fn testExtensionPublisherProviderSubscriberFactory() {
    let container = load(
        php_array!["hubs" => php_array![
            "default" => php_array![
                "url" => "https://demo.mercure.rocks/hub",
                "publisher" => php_array!["provider" => "app.custom_token_provider"],
                "subscriber" => php_array!["factory" => "app.custom_token_factory"],
            ],
        ]],
        false,
    );

    assert!(container.has_definition("mercure.hub.default"));
    // Provider is used directly by reference
    assert_eq!(
        reference_id(&argument(&container, "mercure.hub.default", 1)),
        "app.custom_token_provider"
    );

    // No JWT provider service registered (custom service used directly)
    assert!(!container.has_definition("mercure.hub.default.jwt.provider"));

    assert_eq!(
        reference_id(&argument(&container, "mercure.hub.default", 2)),
        ".lazy.mercure.hub.default.subscriber.jwt.factory.default_claims"
    );
    assert_eq!(
        reference_id(&argument(
            &container,
            "mercure.hub.default.subscriber.jwt.factory.default_claims",
            0
        )),
        "app.custom_token_factory"
    );
    assert!(has_alias(
        &container,
        &alias("Jwt\\TokenFactoryInterface", "default")
    ));
}

#[test]
fn testExtensionPublisherValueSubscriberSecret() {
    let container = load(
        php_array!["hubs" => php_array![
            "default" => php_array![
                "url" => "https://demo.mercure.rocks/hub",
                "protocol_version" => "0.x",
                "publisher" => php_array!["value" => JWT],
                "subscriber" => php_array!["secret" => "subscriber-key"],
            ],
        ]],
        false,
    );

    assert_eq!(
        class(&container, "mercure.hub.default.jwt.provider").as_deref(),
        Some(STATIC_TOKEN_PROVIDER)
    );
    assert_eq!(
        argument(&container, "mercure.hub.default.subscriber.jwt.factory", 0),
        Value::from("subscriber-key")
    );
    assert_eq!(
        reference_id(&argument(&container, "mercure.hub.default", 2)),
        ".lazy.mercure.hub.default.subscriber.jwt.factory"
    );
}

#[test]
fn testExtensionBuiltinHubWithSubscriberOnly() {
    let container = load(
        php_array!["hubs" => php_array![
            "default" => php_array![
                "public_url" => "https://demo.mercure.rocks/hub",
                "protocol_version" => "0.x",
                "subscriber" => php_array!["secret" => "subscriber-key"],
            ],
        ]],
        false,
    );

    assert!(argument(&container, "mercure.hub.default", 1).is_null());
    assert_eq!(
        reference_id(&argument(&container, "mercure.hub.default", 2)),
        ".lazy.mercure.hub.default.subscriber.jwt.factory"
    );
    assert!(has_alias(
        &container,
        &alias("Jwt\\TokenFactoryInterface", "default")
    ));
}

#[test]
fn testExtensionSubscriberOnlyRequiresPublisherWithUrl() {
    let (class, message) = load_error(
        php_array!["hubs" => php_array![
            "default" => php_array![
                "url" => "https://demo.mercure.rocks/hub",
                "subscriber" => php_array!["secret" => "subscriber-key"],
            ],
        ]],
        &MercureExtension::default(),
    );

    assert_eq!(class, INVALID_CONFIGURATION);
    assert!(message.contains(
        "You must specify at least one of \"publisher\", \"jwt\", and \"jwt_provider\"."
    ));
}

#[test]
fn testExtensionCannotMixJwtAndPublisher() {
    let (class, _) = load_error(
        php_array!["hubs" => php_array![
            "default" => php_array![
                "url" => "https://demo.mercure.rocks/hub",
                "jwt" => php_array!["value" => "some-token"],
                "publisher" => php_array!["value" => "another-token"],
            ],
        ]],
        &MercureExtension::default(),
    );

    assert_eq!(class, INVALID_CONFIGURATION);
}

#[test]
fn testExtensionSharedSecretOptimization() {
    let container = load(
        php_array!["hubs" => php_array![
            "default" => php_array![
                "url" => "https://demo.mercure.rocks/hub",
                "protocol_version" => "0.x",
                "publisher" => php_array!["secret" => "!SameKey!", "topics" => list(&["*"])],
                "subscriber" => php_array!["secret" => "!SameKey!"],
            ],
        ]],
        false,
    );

    // Shared-secret optimization: single LcobucciFactory as
    // mercure.hub.default.jwt.factory
    assert!(container.has_definition("mercure.hub.default.jwt.factory"));
    assert_eq!(
        argument(&container, "mercure.hub.default.jwt.factory", 0),
        Value::from("!SameKey!")
    );

    // No separate publisher/subscriber factories
    assert!(!container.has_definition("mercure.hub.default.publisher.jwt.factory"));
    assert!(!container.has_definition("mercure.hub.default.subscriber.jwt.factory"));

    // Publisher and subscriber share the lazy factory
    assert_eq!(
        reference_id(&argument(&container, "mercure.hub.default.jwt.provider", 0)),
        ".lazy.mercure.hub.default.jwt.factory"
    );
    assert_eq!(
        reference_id(&argument(&container, "mercure.hub.default", 2)),
        ".lazy.mercure.hub.default.jwt.factory"
    );
    assert!(has_alias(
        &container,
        &alias("Jwt\\TokenFactoryInterface", "default")
    ));
}

#[test]
fn testClearsTheSubscriberCookieOnLogoutByDefault() {
    let container = load(
        php_array!["hubs" => php_array![
            "default" => php_array!["url" => "https://demo.mercure.rocks/hub", "jwt" => JWT],
        ]],
        false,
    );

    assert!(container.has_definition(CLEAR_COOKIE_LISTENER));
    let tags = container
        .get_definition(CLEAR_COOKIE_LISTENER)
        .unwrap()
        .tag("kernel.event_listener");
    assert!(Value::Array(tags).identical(&Value::Array(PhpArray::list([
        Value::Array(php_array!["event" => LogoutEvent::CLASS, "method" => "onLogout"]),
        Value::Array(php_array![
            "event" => "kernel.response",
            "method" => "onKernelResponse",
            "priority" => -20,
        ]),
    ]))));
}

#[test]
fn testClearCookieOnLogoutCanBeDisabled() {
    let container = load(
        php_array![
            "hubs" => php_array![
                "default" => php_array!["url" => "https://demo.mercure.rocks/hub", "jwt" => JWT],
            ],
            "clear_cookie_on_logout" => false,
        ],
        false,
    );

    assert!(!container.has_definition(CLEAR_COOKIE_LISTENER));
}
