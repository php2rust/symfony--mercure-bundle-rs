//! Builds the hub services that depend on `url` and `public_url` at
//! run time, once they are resolved.
//!
//! This cannot be done while the container is built: `url` usually comes
//! from an environment variable, which is still an unresolved placeholder
//! at that point, and `FrankenPHP` only defines `mercure_publish()` when
//! serving a request (here: [`mercure::franken_php_hub::define_mercure_publish`]).
//!
//! Upstream: symfony/mercure-bundle src/HubFactory.php

#![expect(
    clippy::disallowed_types,
    reason = "hubs, token factories and providers are shared services (Arc), as in PHP"
)]

use std::sync::Arc;

use mercure::franken_php_hub::{FrankenPhpHub, mercure_publish_exists};
use mercure::http::SharedHttpClient;
use mercure::hub::{Hub, HubOptions};
use mercure::hub_interface::SharedHub;
use mercure::jwt::factory_token_provider::FactoryTokenProvider;
use mercure::jwt::token_factory_interface::SharedTokenFactory;
use mercure::jwt::token_provider_interface::SharedTokenProvider;
use mercure::{Error, Grant, ProtocolVersion, Result};
use php_value::{PhpArray, Value, php_array};

/// `HubFactory::class`.
pub const CLASS: &str = "Symfony\\Bundle\\MercureBundle\\HubFactory";

/// `HubFactory::create()`'s arguments: those of `Hub::__construct()`,
/// with `url` and the token provider made optional (a hub served by
/// `FrankenPHP`'s built-in Mercure has neither).
#[derive(Default)]
pub struct HubArguments {
    /// `$url`.
    pub url: Option<String>,
    /// `$tokenProvider`.
    pub token_provider: Option<SharedTokenProvider>,
    /// `$tokenFactory`.
    pub token_factory: Option<SharedTokenFactory>,
    /// `$publicUrl`.
    pub public_url: Option<String>,
    /// `$httpClient`.
    pub http_client: Option<SharedHttpClient>,
    /// `$cookieName`.
    pub cookie_name: Option<String>,
    /// `$protocolVersion` (PHP has no default: `None` is `V1`).
    pub protocol_version: Option<ProtocolVersion>,
}

/// `HubFactory::create(...)`: a [`Hub`] when `url` is set and not empty,
/// else `FrankenPHP`'s built-in hub.
pub fn create(arguments: HubArguments) -> Result<SharedHub> {
    let protocol_version = arguments.protocol_version.unwrap_or(ProtocolVersion::V1);
    if let Some(url) = arguments.url.filter(|url| !url.is_empty()) {
        let Some(token_provider) = arguments.token_provider else {
            return Err(Error::logic(
                "A hub with a \"url\" needs a JSON Web Token to publish with: set one of the \"jwt\", \"jwt.provider\" or \"jwt.factory\" options.",
            ));
        };
        let hub = Hub::new(
            url,
            token_provider,
            HubOptions {
                jwt_factory: arguments.token_factory,
                public_url: arguments.public_url,
                http_client: arguments.http_client,
                cookie_name: arguments.cookie_name,
                protocol_version: Some(protocol_version),
            },
        )?;
        return Ok(Arc::new(hub));
    }

    if !mercure_publish_exists() {
        return Err(Error::logic(
            "No \"url\" is configured for this hub, which selects FrankenPHP's built-in Mercure hub, but the mercure_publish() function it publishes through is not available. Enable the \"mercure\" directive of your FrankenPHP server, or set the \"url\" option to the hub to publish to.",
        ));
    }

    let Some(public_url) = arguments.public_url.filter(|url| !url.is_empty()) else {
        return Err(Error::logic(
            "FrankenPHP's built-in Mercure hub needs the URL browsers subscribe to: set the \"public_url\" option.",
        ));
    };

    Ok(Arc::new(FrankenPhpHub::new(
        public_url,
        arguments.token_factory,
        arguments.cookie_name,
        protocol_version,
    )))
}

/// `HubFactory::createPublisherTokenProvider($factory, $grants,
/// $audience)`.
///
/// The publisher token is sent to `url`, while a hub pinning its
/// resource identifier to `public_url` expects that one; it never
/// reaches browsers, so it can carry both.
pub fn create_publisher_token_provider(
    factory: SharedTokenFactory,
    grants: Vec<Grant>,
    audience: &[Option<String>],
) -> FactoryTokenProvider {
    // array_values(array_unique(array_filter($audience, ...)))
    let mut unique: Vec<&str> = Vec::new();
    for url in audience.iter().flatten() {
        if !url.is_empty() && !unique.contains(&url.as_str()) {
            unique.push(url);
        }
    }
    let claims = match unique.as_slice() {
        [] => PhpArray::new(),
        [single] => php_array!["aud" => *single],
        many => {
            php_array!["aud" => Value::Array(PhpArray::list(many.iter().map(|&u| Value::from(u))))]
        }
    };
    FactoryTokenProvider::new(factory, grants, claims)
}
