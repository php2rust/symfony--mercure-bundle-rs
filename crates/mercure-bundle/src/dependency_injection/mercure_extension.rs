//! Port of `Symfony\Bundle\MercureBundle\DependencyInjection\MercureExtension`.
//!
//! It registers the hubs, their token providers and factories, the hub
//! registry, `Authorization`, `Discovery`, the cookie subscriber, the
//! listener that clears the cookies on logout, the
//! Twig extension and, with the profiler, the traceable hubs and the data
//! collector.
//!
//! PHP's `class_exists()` checks: `SetCookieSubscriber`,
//! `Twig\Environment` and the Twig `MercureExtension` are dependencies
//! of this crate, so they exist; web-token's `JWK` is the stand-in of
//! symfony--mercure-rs, so it exists too (the constructor argument still
//! overrides the check, as upstream's tests use it). symfony/security-http's
//! `LogoutEvent` exists with the feature `security-http`. symfony/stopwatch's
//! `Stopwatch` and symfony/ux-turbo's `Broadcaster` exist when the
//! container's class registry has them, as installing the package does
//! in PHP.
//!
//! Upstream: symfony/mercure-bundle src/DependencyInjection/MercureExtension.php

use mercure::ProtocolVersion;
use php2rs_compatibility_tools::value::{Key, PhpArray, Value, php_array};
use symfony_config::ConfigurationInterface;
use symfony_dependency_injection::argument::IteratorArgument;
#[cfg(feature = "security-http")]
use symfony_dependency_injection::argument::ServiceClosureArgument;
use symfony_dependency_injection::container_interface::InvalidBehavior;
use symfony_dependency_injection::definition::Definition;
use symfony_dependency_injection::exception::{Error, ErrorKind};
use symfony_dependency_injection::extension::{Extension, ExtensionInterface};
use symfony_dependency_injection::reference::Reference;
use symfony_dependency_injection::{ContainerBuilder, Result};
#[cfg(feature = "security-http")]
use symfony_http_kernel::http_kernel::KernelEvents;
#[cfg(feature = "security-http")]
use symfony_security_http::event::LogoutEvent;

use super::configuration::{CLASS as CONFIGURATION, Configuration, isset, lookup};
use crate::classes::{
    AUTHORIZATION, CALLABLE_TOKEN_PROVIDER, DEFAULT_CLAIMS_TOKEN_FACTORY, DISCOVERY,
    FACTORY_TOKEN_PROVIDER, GRANT, HUB_INTERFACE, HUB_REGISTRY, INVALID_CONFIGURATION_EXCEPTION,
    LCOBUCCI_FACTORY, REMOTE_HUB_INTERFACE, SET_COOKIE_SUBSCRIBER, STATIC_TOKEN_PROVIDER,
    TOKEN_FACTORY_INTERFACE, TOKEN_PROVIDER_INTERFACE, TRACEABLE_HUB, TURBO_BROADCASTER,
    TURBO_STREAM_LISTEN_RENDERER, TWIG_MERCURE_EXTENSION, UPDATE_HANDLER, WEB_TOKEN_FACTORY,
};
use crate::data_collector::mercure_data_collector::CLASS as MERCURE_DATA_COLLECTOR;
#[cfg(feature = "security-http")]
use crate::event_listener::clear_subscriber_cookie_on_logout_listener::CLASS as CLEAR_SUBSCRIBER_COOKIE_ON_LOGOUT_LISTENER;
use crate::hub_factory::CLASS as HUB_FACTORY;
use crate::protocol_version::from_case;

/// `MercureExtension::class`.
pub const CLASS: &str = "Symfony\\Bundle\\MercureBundle\\DependencyInjection\\MercureExtension";

/// `Stopwatch::class`.
const STOPWATCH: &str = "Symfony\\Component\\Stopwatch\\Stopwatch";

/// `final class MercureExtension extends Extension`.
#[derive(Debug)]
pub struct MercureExtension {
    base: Extension,
    web_token_library_installed: Option<bool>,
}

impl Default for MercureExtension {
    fn default() -> Self {
        Self::new(None)
    }
}

/// An `InvalidConfigurationException`.
fn invalid_configuration(message: String) -> Error {
    Error::new(
        ErrorKind::Other(INVALID_CONFIGURATION_EXCEPTION.to_owned()),
        message,
    )
}

/// `[$class, $method]`.
fn callable(class: &str, method: &str) -> Value {
    Value::Array(PhpArray::list([Value::from(class), Value::from(method)]))
}

/// `$array[$key] ?? null`.
fn get(value: &Value, path: &[&str]) -> Value {
    lookup(value, path).cloned().unwrap_or_default()
}

/// A config value used as a service ID or a string argument.
fn text(value: &Value) -> String {
    value
        .to_php_string()
        .map_or_else(String::new, |s| s.to_string_lossy().into_owned())
}

/// `$hub['protocol_version']` (a `ProtocolVersion` case).
fn version_of(hub: &Value) -> Option<ProtocolVersion> {
    lookup(hub, &["protocol_version"]).and_then(from_case)
}

impl MercureExtension {
    /// `new MercureExtension($webTokenLibraryInstalled)`: `None` checks
    /// whether web-token/jwt-library is installed.
    #[must_use]
    pub fn new(web_token_library_installed: Option<bool>) -> Self {
        Self {
            base: Extension::new(CLASS),
            web_token_library_installed,
        }
    }

    /// `load($configs, $container)`.
    #[expect(clippy::too_many_lines, reason = "one upstream method")]
    fn do_load(&self, configs: &[Value], container: &mut ContainerBuilder) -> Result<()> {
        let config = Value::Array(self.base.process_configuration(&Configuration, configs)?);
        let hubs_config = match lookup(&config, &["hubs"]) {
            Some(Value::Array(hubs)) if !hubs.is_empty() => hubs.clone(),
            _ => return Ok(()),
        };

        let mut default_hub_id: Option<String> = None;
        let mut default_hub_is_remote = false;
        let mut traceable_hubs = PhpArray::new();
        let mut hubs = PhpArray::new();
        let mut default_hub_name: Option<String> = None;
        let debug = container.get_parameter("kernel.debug")?.is_truthy();
        let enable_profiler = match lookup(&config, &["enable_profiler"]) {
            Some(enabled) if !enabled.is_null() => enabled.is_truthy(),
            _ => debug,
        } && container.class_registry().class(STOPWATCH).is_some();
        let turbo_installed = container
            .class_registry()
            .class(TURBO_BROADCASTER)
            .is_some();
        for (key, hub) in hubs_config.iter() {
            let name = text(&key.to_value());
            let url = get(hub, &["url"]);
            let remote_hub = match &url {
                Value::Null => false,
                Value::String(url) => !url.is_empty(),
                _ => true,
            };
            let protocol_version_case = get(hub, &["protocol_version"]);
            let protocol_version = version_of(hub);
            // browsers drop "__Secure-" cookies over plain HTTP; this is
            // also the hub's "playground" default
            let cookie_name = match get(hub, &["cookie_name"]) {
                Value::Null if debug && protocol_version == Some(ProtocolVersion::V1) => {
                    Value::from("mercure_access_token")
                }
                other => other,
            };

            let mut token_factory: Option<String> = None;
            let mut token_provider: Option<String> = None;
            if isset(hub, &["jwt"]) {
                let jwt = get(hub, &["jwt"]);
                if isset(&jwt, &["value"]) {
                    token_provider = Some(register_static_token_provider(
                        container,
                        &name,
                        get(&jwt, &["value"]),
                    )?);
                } else if isset(&jwt, &["provider"]) {
                    token_provider = Some(text(&get(&jwt, &["provider"])));
                } else {
                    // 'factory', or 'secret', must be set.
                    let factory = self.register_lazy_token_factory(
                        container,
                        &name,
                        &format!("mercure.hub.{name}.jwt.factory"),
                        &jwt,
                        "jwt",
                        hub,
                    )?;
                    token_provider = Some(register_factory_token_provider(
                        container,
                        &name,
                        &factory,
                        list_or_empty(&jwt, "publish"),
                        list_or_empty(&jwt, "subscribe"),
                        &publisher_audience(hub, &jwt),
                    )?);
                    token_factory = Some(factory);
                }
            } else if isset(hub, &["jwt_provider"]) {
                let jwt_provider = text(&get(hub, &["jwt_provider"]));
                let provider = format!("mercure.hub.{name}.jwt.provider");
                container
                    .register(&provider, Some(CALLABLE_TOKEN_PROVIDER))?
                    .add_argument(Reference::new(jwt_provider))
                    .add_tag("mercure.jwt.provider", PhpArray::new());
                token_provider = Some(provider);
            } else {
                let publisher = lookup(hub, &["publisher"]).filter(|v| !v.is_null());
                let subscriber = lookup(hub, &["subscriber"]).filter(|v| !v.is_null());
                let shared_factory = match (publisher, subscriber) {
                    (Some(publisher), Some(subscriber)) => {
                        !isset(publisher, &["factory"])
                            && !isset(subscriber, &["factory"])
                            && signing_options(publisher).identical(&signing_options(subscriber))
                    }
                    _ => false,
                };

                if let Some(subscriber) = subscriber {
                    let factory_id = if shared_factory {
                        format!("mercure.hub.{name}.jwt.factory")
                    } else {
                        format!("mercure.hub.{name}.subscriber.jwt.factory")
                    };
                    token_factory = Some(self.register_lazy_token_factory(
                        container,
                        &name,
                        &factory_id,
                        subscriber,
                        "subscriber",
                        hub,
                    )?);
                }

                if let Some(publisher) = publisher {
                    if isset(publisher, &["value"]) {
                        token_provider = Some(register_static_token_provider(
                            container,
                            &name,
                            get(publisher, &["value"]),
                        )?);
                    } else if isset(publisher, &["provider"]) {
                        token_provider = Some(text(&get(publisher, &["provider"])));
                    } else {
                        let publisher_factory = match (&token_factory, shared_factory) {
                            (Some(factory), true) => factory.clone(),
                            _ => self.register_lazy_token_factory(
                                container,
                                &name,
                                &format!("mercure.hub.{name}.publisher.jwt.factory"),
                                publisher,
                                "publisher",
                                hub,
                            )?,
                        };
                        token_provider = Some(register_factory_token_provider(
                            container,
                            &name,
                            &publisher_factory,
                            list_or_empty(publisher, "topics"),
                            PhpArray::new(),
                            &publisher_audience(hub, publisher),
                        )?);
                    }
                }
            }

            if let Some(factory) = &token_factory {
                for alias in [
                    name.clone(),
                    format!("{name}Factory"),
                    format!("{name}TokenFactory"),
                ] {
                    container.register_alias_for_argument(
                        factory,
                        TOKEN_FACTORY_INTERFACE,
                        Some(&alias),
                        None,
                    )?;
                }
            }

            if let Some(provider) = &token_provider {
                for alias in [
                    name.clone(),
                    format!("{name}Provider"),
                    format!("{name}TokenProvider"),
                ] {
                    container.register_alias_for_argument(
                        provider,
                        TOKEN_PROVIDER_INTERFACE,
                        Some(&alias),
                        None,
                    )?;
                }
            }

            let hub_id = format!("mercure.hub.{name}");
            hubs.insert(key.clone(), Value::from(Reference::new(hub_id.clone())));
            let default_hub = get(&config, &["default_hub"]);
            let default_hub_name_matches = if default_hub.is_null() {
                true
            } else {
                text(&default_hub) == name
            };
            if default_hub_id.is_none() && default_hub_name_matches {
                default_hub_name = Some(name.clone());
                default_hub_id = Some(hub_id.clone());
                default_hub_is_remote = remote_hub;
            }

            // Hub or FrankenPhpHub: the decision needs the resolved "url",
            // so it belongs to the factory, not here. Arguments mirror
            // Hub::__construct().
            let http_client = if isset(hub, &["http_client"]) {
                Reference::new(text(&get(hub, &["http_client"])))
            } else {
                Reference::with_behavior("http_client", InvalidBehavior::Ignore)
            };
            container
                .register(&hub_id, Some(HUB_INTERFACE))?
                .set_factory(callable(HUB_FACTORY, "create"))
                .add_argument(url)
                .add_argument(token_provider.map_or(Value::Null, |p| Reference::new(p).into()))
                .add_argument(
                    token_factory
                        .as_ref()
                        .map_or(Value::Null, |f| Reference::new(f.clone()).into()),
                )
                .add_argument(get(hub, &["public_url"]))
                .add_argument(http_client)
                .add_argument(cookie_name)
                .add_argument(protocol_version_case)
                .add_tag("mercure.hub", PhpArray::new());

            container.register_alias_for_argument(
                &hub_id,
                HUB_INTERFACE,
                Some(&format!("{name}Hub")),
                None,
            )?;
            container.register_alias_for_argument(&hub_id, HUB_INTERFACE, Some(&name), None)?;
            if remote_hub {
                container.register_alias_for_argument(
                    &hub_id,
                    REMOTE_HUB_INTERFACE,
                    Some(&format!("{name}Hub")),
                    None,
                )?;
                container.register_alias_for_argument(
                    &hub_id,
                    REMOTE_HUB_INTERFACE,
                    Some(&name),
                    None,
                )?;
            }

            let bus = get(hub, &["bus"]);
            let attributes = if bus.is_null() {
                PhpArray::new()
            } else {
                php_array!["bus" => bus]
            };

            let messenger_handler_id = format!("mercure.hub.{name}.message_handler");
            container
                .register(&messenger_handler_id, Some(UPDATE_HANDLER))?
                .add_argument(Reference::new(hub_id.clone()))
                .add_tag("messenger.message_handler", attributes);

            if enable_profiler {
                let traceable = format!("{hub_id}.traceable");
                container
                    .register(&traceable, Some(TRACEABLE_HUB))?
                    .set_decorated_service(Some(&hub_id), None, 0, InvalidBehavior::Exception)?
                    .add_argument(Reference::new(format!("{hub_id}.traceable.inner")))
                    .add_argument(Reference::new("debug.stopwatch"))
                    // not autoconfigured: without it, worker mode piles up
                    // every request's messages
                    .add_tag("kernel.reset", php_array!["method" => "reset"]);

                traceable_hubs.insert(key.clone(), Value::from(Reference::new(traceable)));
            }

            if turbo_installed {
                let renderer = format!("turbo.mercure.{name}.renderer");
                container
                    .register(&renderer, Some(TURBO_STREAM_LISTEN_RENDERER))?
                    .add_argument(Reference::new(hub_id.clone()))
                    // uses an alias dynamically registered in a compiler pass
                    .add_argument(Reference::new("turbo.mercure.stimulus_helper"))
                    .add_argument(Reference::new("turbo.id_accessor"))
                    .add_argument(Reference::new("twig"))
                    .add_tag(
                        "turbo.renderer.stream_listen",
                        php_array!["transport" => name.as_str()],
                    );

                if default_hub_name.as_deref() == Some(name.as_str()) && name != "default" {
                    container.get_definition(&renderer)?.add_tag(
                        "turbo.renderer.stream_listen",
                        php_array!["transport" => "default"],
                    );
                }

                container
                    .register(
                        &format!("turbo.mercure.{name}.broadcaster"),
                        Some(TURBO_BROADCASTER),
                    )?
                    .add_argument(name.as_str())
                    .add_argument(Reference::new(hub_id.clone()))
                    .add_tag("turbo.broadcaster", PhpArray::new());
            }
        }

        let Some(default_hub_id) = default_hub_id else {
            let names: Vec<String> = hubs_config.keys().map(|k| text(&k.to_value())).collect();
            return Err(invalid_configuration(format!(
                "The \"mercure.default_hub\" option refers to the \"{}\" hub, which is not defined. Defined hubs: \"{}\".",
                text(&get(&config, &["default_hub"])),
                names.join("\", \"")
            )));
        };

        if enable_profiler {
            container
                .register("data_collector.mercure", Some(MERCURE_DATA_COLLECTOR))?
                .add_argument(IteratorArgument::new(traceable_hubs))
                .add_tag(
                    "data_collector",
                    php_array![
                        "template" => "@Mercure/Collector/mercure.html.twig",
                        "id" => "mercure",
                    ],
                );
        }

        container.set_alias(HUB_INTERFACE, default_hub_id.as_str())?;
        if default_hub_is_remote {
            container.set_alias(REMOTE_HUB_INTERFACE, default_hub_id.as_str())?;
        }

        container
            .register(HUB_REGISTRY, None)?
            .add_argument(Reference::new(default_hub_id))
            .add_argument(Value::Array(hubs));

        container
            .register(AUTHORIZATION, None)?
            .add_argument(Reference::new(HUB_REGISTRY))
            .add_argument(get(&config, &["default_cookie_lifetime"]));

        container
            .register(DISCOVERY, None)?
            .add_argument(Reference::new(HUB_REGISTRY));

        // `class_exists(SetCookieSubscriber::class)`: symfony/mercure 0.9
        // has it.
        container
            .register(SET_COOKIE_SUBSCRIBER, None)?
            .add_tag("kernel.event_subscriber", php_array!["priority" => -10]);

        #[cfg(feature = "security-http")]
        if get(&config, &["clear_cookie_on_logout"]).is_truthy() {
            container
                .register(CLEAR_SUBSCRIBER_COOKIE_ON_LOGOUT_LISTENER, None)?
                // lazy, so that the response listener doesn't build every
                // hub on every request
                .set_arguments(PhpArray::list([
                    ServiceClosureArgument::new(Value::from(Reference::new(HUB_REGISTRY)))
                        .to_value(),
                    ServiceClosureArgument::new(Value::from(Reference::new(AUTHORIZATION)))
                        .to_value(),
                ]))
                .add_tag(
                    "kernel.event_listener",
                    php_array!["event" => LogoutEvent::CLASS, "method" => "onLogout"],
                )
                // after SetCookieSubscriber (-10), so a cookie set during
                // the logout request can't survive it
                .add_tag(
                    "kernel.event_listener",
                    php_array![
                        "event" => KernelEvents::RESPONSE,
                        "method" => "onKernelResponse",
                        "priority" => -20,
                    ],
                );
        }

        // `class_exists(Environment::class) &&
        // class_exists(TwigMercureExtension::class)`, and the Twig
        // MercureExtension is an `AbstractExtension`.
        container
            .register(TWIG_MERCURE_EXTENSION, None)?
            .set_arguments(PhpArray::list([
                Value::from(Reference::new(HUB_REGISTRY)),
                Value::from(Reference::new(AUTHORIZATION)),
                Value::from(Reference::new("request_stack")),
            ]))
            .add_tag("twig.extension", PhpArray::new());

        Ok(())
    }

    /// `registerLazyTokenFactory(...)`: registers the token factory
    /// configured under `config_path` ("jwt", "publisher" or
    /// "subscriber"), and returns the ID of its lazy wrapper.
    fn register_lazy_token_factory(
        &self,
        container: &mut ContainerBuilder,
        name: &str,
        factory_id: &str,
        jwt: &Value,
        config_path: &str,
        hub: &Value,
    ) -> Result<String> {
        let protocol_version = version_of(hub);
        let mut token_factory = if isset(jwt, &["factory"]) {
            text(&get(jwt, &["factory"]))
        } else {
            self.register_token_factory(container, name, factory_id, jwt, hub, config_path)?
        };

        // "aud" defaults to the hub's own public identifier when not
        // explicitly set; required (along with "iss"/"sub"/"client_id")
        // by RFC 9068 access tokens under protocol 1.0. Baked into the
        // factory itself, not just the token provider, so Authorization
        // and the Twig mercure() function, which call
        // HubInterface::getFactory() directly, get these claims too.
        let mut default_claims = match get(jwt, &["claims"]) {
            Value::Array(claims) => claims,
            _ => PhpArray::new(),
        };
        if protocol_version == Some(ProtocolVersion::V1) {
            let aud = match get(hub, &["public_url"]) {
                Value::Null => get(hub, &["url"]),
                public_url => public_url,
            };
            if !aud.is_null() && !default_claims.contains_key(&Key::from("aud")) {
                default_claims.insert(Key::from("aud"), aud);
            }
        }

        // No wrapping when there is nothing to merge: a 0.x hub without
        // claims must keep minting byte-identical legacy tokens (no
        // "aud"), and a user-supplied factory must pass through untouched.
        if !default_claims.is_empty() {
            let wrapper = format!("{factory_id}.default_claims");
            container
                .register(&wrapper, Some(DEFAULT_CLAIMS_TOKEN_FACTORY))?
                .add_argument(Reference::new(token_factory))
                .add_argument(Value::Array(default_claims));
            token_factory = wrapper;
        }

        let lazy = format!(".lazy.{token_factory}");
        container
            .register(&lazy, Some(TOKEN_FACTORY_INTERFACE))?
            .set_factory(callable("Closure", "fromCallable"))
            .add_argument(Value::Array(PhpArray::list([
                Value::from(Reference::new(token_factory)),
                Value::from("create"),
            ])));

        Ok(lazy)
    }

    /// `registerTokenFactory(...)`: registers the token factory built from
    /// "secret" or "`jwks_uri`" at `factory_id`.
    fn register_token_factory(
        &self,
        container: &mut ContainerBuilder,
        name: &str,
        factory_id: &str,
        jwt: &Value,
        hub: &Value,
        config_path: &str,
    ) -> Result<String> {
        let protocol_version = version_of(hub);
        // Fail at compile time rather than on the first minted token: RFC
        // 9068 access tokens require these claims, and LcobucciFactory's
        // run-time exception can't point at the bundle option to set.
        // "aud" is exempt, it defaults to the hub's own URL.
        if protocol_version == Some(ProtocolVersion::V1) {
            let missing: Vec<&str> = ["iss", "sub", "client_id"]
                .into_iter()
                .filter(|claim| !get(jwt, &["claims", claim]).is_truthy())
                .collect();
            if !missing.is_empty() {
                return Err(invalid_configuration(format!(
                    "The \"mercure.hubs.{name}.{config_path}.claims\" option must define the \"{}\" claim(s): they are required by RFC 9068 access tokens when \"protocol_version\" is \"1.0\" and \"{config_path}.secret\" or \"{config_path}.jwks_uri\" is used.",
                    missing.join("\", \"")
                )));
            }
        }

        let protocol_version_case = get(hub, &["protocol_version"]);
        if !isset(jwt, &["jwks_uri"]) {
            let algorithm = match get(jwt, &["algorithm"]) {
                Value::Null => Value::from("hmac.sha256"),
                algorithm => algorithm,
            };
            let passphrase = match get(jwt, &["passphrase"]) {
                Value::Null => Value::from(""),
                passphrase => passphrase,
            };
            container
                .register(factory_id, Some(LCOBUCCI_FACTORY))?
                .add_argument(get(jwt, &["secret"]))
                .add_argument(algorithm)
                // RFC 9068 access tokens are expected to carry an "exp"
                // claim; a resource server may reject one that doesn't.
                // The legacy "mercure" claim has no such expectation, so
                // only protocol 1.0 gets an automatic lifetime here,
                // preserving the 0.x non-expiring default.
                .add_argument(if protocol_version == Some(ProtocolVersion::V1) {
                    Value::Int(0)
                } else {
                    Value::Null
                })
                .add_argument(passphrase)
                .add_argument(protocol_version_case)
                .add_tag("mercure.jwt.factory", PhpArray::new());

            return Ok(factory_id.to_owned());
        }

        // `class_exists(JWK::class)`: the jose stand-in of
        // symfony--mercure-rs.
        if !self.web_token_library_installed.unwrap_or(true) {
            return Err(Error::new(
                ErrorKind::Other("LogicException".to_owned()),
                format!(
                    "The \"{name}\" hub is configured with \"{config_path}.jwks_uri\", but the \"web-token/jwt-library\" package required to fetch the signing key from a JSON Web Key Set is not installed. Try running \"composer require web-token/jwt-library\", or configure \"mercure.hubs.{name}.{config_path}.factory\" to point to your own token factory service."
                ),
            ));
        }

        let algorithm = match get(jwt, &["algorithm"]) {
            Value::Null => Value::from("HS256"),
            algorithm => algorithm,
        };
        container
            .register(factory_id, Some(WEB_TOKEN_FACTORY))?
            .set_factory(callable(WEB_TOKEN_FACTORY, "fromJwksUri"))
            .set_argument("$jwksUri", get(jwt, &["jwks_uri"]))
            .set_argument(
                "$httpClient",
                Reference::with_behavior("http_client", InvalidBehavior::Ignore),
            )
            .set_argument("$algorithm", algorithm)
            .set_argument("$keyId", get(jwt, &["key_id"]))
            // this branch only exists for protocol 1.0 (the "jwks_uri"
            // config option requires it), so, unlike LcobucciFactory's,
            // this lifetime default is unconditional; see the comment
            // there.
            .set_argument("$jwtLifetime", Value::Int(0))
            .add_tag("mercure.jwt.factory", PhpArray::new());

        Ok(factory_id.to_owned())
    }
}

/// `$jwt[$key] ?? []`.
fn list_or_empty(jwt: &Value, key: &str) -> PhpArray {
    match get(jwt, &[key]) {
        Value::Array(list) => list,
        _ => PhpArray::new(),
    }
}

/// `registerStaticTokenProvider($container, $name, $token)`.
fn register_static_token_provider(
    container: &mut ContainerBuilder,
    name: &str,
    token: Value,
) -> Result<String> {
    let token_provider = format!("mercure.hub.{name}.jwt.provider");
    container
        .register(&token_provider, Some(STATIC_TOKEN_PROVIDER))?
        .add_argument(token)
        .add_tag("mercure.jwt.provider", PhpArray::new());

    Ok(token_provider)
}

/// `registerFactoryTokenProvider(...)`.
fn register_factory_token_provider(
    container: &mut ContainerBuilder,
    name: &str,
    token_factory: &str,
    publish: PhpArray,
    subscribe: PhpArray,
    audience: &PhpArray,
) -> Result<String> {
    // Always grant both actions, even over an empty topic list: this
    // preserves the legacy claim's exact historical shape (a "mercure"
    // object with "publish"/"subscribe" keys, always present). Under
    // protocol 1.0 an empty-topics grant is inert either way. Inline
    // Definitions, not live Grant instances: the compiled container can
    // only dump an argument it knows how to (re)construct, not an
    // already-built object.
    let grant = |action: &str, topics: PhpArray| {
        Definition::new(
            Some(GRANT),
            PhpArray::list([
                Value::Array(PhpArray::list([Value::from(action)])),
                Value::Array(topics),
            ]),
        )
        .to_value()
    };
    let grants = PhpArray::list([grant("publish", publish), grant("subscribe", subscribe)]);

    let token_provider = format!("mercure.hub.{name}.jwt.provider");
    let definition = container.register(&token_provider, Some(FACTORY_TOKEN_PROVIDER))?;
    definition
        .add_argument(Reference::new(token_factory))
        .add_argument(Value::Array(grants))
        .add_tag("mercure.jwt.factory", PhpArray::new());
    if !audience.is_empty() {
        definition
            .set_factory(callable(HUB_FACTORY, "createPublisherTokenProvider"))
            .add_argument(Value::Array(audience.clone()));
    }

    Ok(token_provider)
}

/// `publisherAudience($hub, $jwt, $protocolVersion)`.
fn publisher_audience(hub: &Value, jwt: &Value) -> PhpArray {
    if version_of(hub) != Some(ProtocolVersion::V1) || isset(jwt, &["claims", "aud"]) {
        return PhpArray::new();
    }

    // array_values(array_filter([$hub['url'] ?? null, $hub['public_url'] ?? null]))
    PhpArray::list(
        [get(hub, &["url"]), get(hub, &["public_url"])]
            .into_iter()
            .filter(Value::is_truthy),
    )
}

/// `signingOptions($jwt)`: `array_intersect_key()` with the signing keys.
fn signing_options(jwt: &Value) -> Value {
    const KEYS: [&str; 6] = [
        "secret",
        "passphrase",
        "algorithm",
        "jwks_uri",
        "key_id",
        "claims",
    ];
    let mut options = PhpArray::new();
    if let Some(jwt) = jwt.as_array() {
        for (key, value) in jwt.iter() {
            if KEYS.iter().any(|k| Key::from(*k) == *key) {
                options.insert(key.clone(), value.clone());
            }
        }
    }
    Value::Array(options)
}

impl ExtensionInterface for MercureExtension {
    fn class(&self) -> &str {
        CLASS
    }

    fn load(&self, configs: &[Value], container: &mut ContainerBuilder) -> Result<()> {
        self.do_load(configs, container)
    }

    /// `getAlias()`: `mercure`, by the naming convention.
    fn get_alias(&self) -> String {
        "mercure".to_owned()
    }

    fn is_extension(&self) -> bool {
        true
    }

    fn get_processed_configs(&self) -> Option<Vec<PhpArray>> {
        Some(self.base.get_processed_configs())
    }

    /// `getConfiguration()` finds `Configuration` in the extension's
    /// namespace.
    fn get_configuration_class(
        &self,
        _config: &[Value],
        _container: &mut ContainerBuilder,
    ) -> Option<String> {
        Some(CONFIGURATION.to_owned())
    }

    fn get_configuration(
        &self,
        _config: &[Value],
        _container: &ContainerBuilder,
    ) -> Option<Box<dyn ConfigurationInterface>> {
        Some(Box::new(Configuration))
    }
}
