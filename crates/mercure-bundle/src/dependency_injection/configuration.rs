//! `MercureExtension` configuration structure: the `mercure` tree.
//!
//! `protocol_version` is an enum node of `ProtocolVersion`
//! ([`crate::protocol_version`]); symfony-rs's config has `enumFqcn()`,
//! so upstream's fallback for symfony/config < 7.3 is not needed.
//!
//! Upstream: symfony/mercure-bundle src/DependencyInjection/Configuration.php

use mercure::ProtocolVersion;
use php2rs_compatibility_tools::value::{Key, Value};
use symfony_config::definition::DEFAULT_DEPRECATION_MESSAGE;
use symfony_config::definition::builder::{
    ArrayNodeDefinition, EnumNodeDefinition, NodeBuilder, TreeBuilder,
};
use symfony_config::{Class, ConfigurationInterface, Error};

use crate::protocol_version::{self, from_case};

/// `Configuration::class`.
pub const CLASS: &str = "Symfony\\Bundle\\MercureBundle\\DependencyInjection\\Configuration";

/// `final class Configuration implements ConfigurationInterface`.
#[derive(Debug, Default, Clone, Copy)]
pub struct Configuration;

/// `isset($v['a']['b']...)`.
pub(crate) fn isset(value: &Value, path: &[&str]) -> bool {
    lookup(value, path).is_some_and(|v| !v.is_null())
}

/// `$v['a']['b']...`, `None` when a key is missing.
pub(crate) fn lookup<'a>(value: &'a Value, path: &[&str]) -> Option<&'a Value> {
    path.iter()
        .try_fold(value, |value, key| value.as_array()?.get(&Key::from(*key)))
}

/// The validation rules of a hub, in upstream's order: the condition and
/// the message of each `->validate()->ifTrue(...)->thenInvalid(...)`.
/// "jwt", "publisher" and "subscriber" validate their own options.
type Rule = (fn(&Value) -> bool, &'static str);

const HUB_RULES: [Rule; 3] = [
    (
        |v| {
            (isset(v, &["jwt"]) || isset(v, &["jwt_provider"]))
                && (isset(v, &["publisher"]) || isset(v, &["subscriber"]))
        },
        "\"jwt\"/\"jwt_provider\" and \"publisher\"/\"subscriber\" cannot be used together.",
    ),
    (
        |v| {
            isset(v, &["url"])
                && !isset(v, &["jwt"])
                && !isset(v, &["jwt_provider"])
                && !isset(v, &["publisher"])
        },
        "You must specify at least one of \"publisher\", \"jwt\", and \"jwt_provider\".",
    ),
    (
        |v| isset(v, &["jwt"]) && isset(v, &["jwt_provider"]),
        "\"jwt\" and \"jwt_provider\" cannot be used together.",
    ),
];

/// `ProtocolVersion::V1 !== $v['protocol_version']`.
fn not_v1(value: &Value) -> bool {
    lookup(value, &["protocol_version"]).and_then(from_case) != Some(ProtocolVersion::V1)
}

/// The hub's last rule, for a protocol version before 1.0: "`jwks_uri`"
/// needs `WebTokenFactory`.
fn reject_jwks_uri(hub: Value) -> Result<Value, Error> {
    for key in ["jwt", "publisher", "subscriber"] {
        if isset(&hub, &[key, "jwks_uri"]) {
            return Err(Error::new(
                Class::InvalidArgument,
                format!(
                    "\"{key}.jwks_uri\" requires \"protocol_version: 1.0\", as it is only supported by WebTokenFactory."
                ),
            ));
        }
    }
    Ok(hub)
}

impl ConfigurationInterface for Configuration {
    /// `getConfigTreeBuilder()`.
    fn get_config_tree_builder(&self) -> Result<TreeBuilder, Error> {
        let tree_builder = TreeBuilder::new("mercure")?;
        let root_node = tree_builder.get_root_node();
        let root = root_node.fix_xml_config("hub", None).children();

        let hubs = root
            .array_node("hubs", None)?
            .use_attribute_as_key("name", true)
            .normalize_keys(false);
        let hub = hubs.array_prototype()?;
        let children = hub.children();
        // both default to null: which hub implementation an empty "url"
        // selects is decided at run time by HubFactory, not here. See
        // HubFactory::create().
        children
            .scalar_node("url")?
            .default_null()?
            .info("URL of the hub's publish endpoint. Leave empty to publish through FrankenPHP's built-in Mercure hub.")
            .example("https://demo.mercure.rocks/.well-known/mercure")?;
        children
            .scalar_node("public_url")?
            .default_null()?
            .info("URL of the hub's public endpoint")
            .example("https://demo.mercure.rocks/.well-known/mercure")?;
        children
            .append(&publisher_node()?)
            .append(&subscriber_node()?)
            .append(&jwt_node()?);
        children
            .scalar_node("jwt_provider")?
            .info("The ID of a service to call to generate the JSON Web Token.")
            .set_deprecated(
                "symfony/mercure-bundle",
                "0.3",
                "The child node \"%node%\" at path \"%path%\" is deprecated, use \"jwt.provider\" instead.",
            );
        children.scalar_node("bus")?.info("Name of the Messenger bus where the handler for this hub must be registered. Default to the default bus if Messenger is enabled.");
        children.scalar_node("http_client")?.info("The ID of the HTTP client service to publish to this hub with, e.g. a scoped client with a short timeout. Defaults to \"http_client\".");
        children.append(&protocol_version_node()?);
        children
            .scalar_node("cookie_name")?
            .default_null()?
            .info("Name of the subscriber authorization cookie. Defaults to a value computed from \"protocol_version\" when not set: \"__Secure-mercure_access_token\" for \"1.0\" (\"mercure_access_token\" in debug mode, matching the hub's \"playground\" mode), \"mercureAuthorization\" for \"0.x\".");
        for (condition, message) in HUB_RULES {
            hub.validate()
                .if_true_with(condition)
                .then_invalid(message)
                .end()?;
        }
        hub.validate()
            .if_true_with(not_v1)
            .then(reject_jwks_uri)
            .end()?;

        root.scalar_node("default_hub")?;
        root.integer_node("default_cookie_lifetime")?
            .default_null()?
            .info("Default lifetime of the cookie containing the JWT, in seconds. Defaults to the value of \"framework.session.cookie_lifetime\".");
        root.boolean_node("clear_cookie_on_logout")?
            .default_true()?
            .info("Clear the subscriber authorization cookie of every hub when the user logs out. Requires \"symfony/security-http\".");
        root.boolean_node("enable_profiler")?
            .info("Enable Symfony Web Profiler integration.")
            .set_deprecated("symfony/mercure-bundle", "0.3", DEFAULT_DEPRECATION_MESSAGE);

        Ok(tree_builder)
    }
}

/// `publisherNode()`.
fn publisher_node() -> Result<ArrayNodeDefinition, Error> {
    let node = ArrayNodeDefinition::new("publisher");
    node.info("Configuration of the JSON Web Token used to publish to this hub. Use with \"subscriber\" to sign publisher and subscriber tokens with different keys.");
    let children = node.children();
    children
        .scalar_node("value")?
        .info("JSON Web Token to use to publish to this hub.");
    children
        .scalar_node("provider")?
        .info("The ID of a service implementing TokenProviderInterface.");
    children.scalar_node("factory")?.info("The ID of a service implementing TokenFactoryInterface, used to create the JSON Web Token.");
    topics_node(
        &children,
        "topics",
        "A list of topics to allow publishing to when using the given factory to generate the JWT.",
    )?;

    forbid_together(&node, "publisher", "value", "provider")?;
    require_one_of(
        &node,
        "publisher",
        &["value", "provider", "factory", "secret", "jwks_uri"],
    )?;

    add_signing_nodes(node, "publisher")
}

/// `subscriberNode()`.
fn subscriber_node() -> Result<ArrayNodeDefinition, Error> {
    let node = ArrayNodeDefinition::new("subscriber");
    node.info("Configuration of the JSON Web Tokens created for subscribers (e.g. the authorization cookie).");
    node.children()
        .scalar_node("factory")?
        .info("The ID of a service implementing TokenFactoryInterface, used to create the JSON Web Tokens.");

    require_one_of(&node, "subscriber", &["factory", "secret", "jwks_uri"])?;

    add_signing_nodes(node, "subscriber")
}

/// `jwtNode()`.
fn jwt_node() -> Result<ArrayNodeDefinition, Error> {
    let node = ArrayNodeDefinition::new("jwt");
    node.before_normalization()
        .if_string()
        .then(|token| {
            Ok(Value::Array(
                php2rs_compatibility_tools::value::php_array!["value" => token],
            ))
        })
        .end()?;
    node.info("JSON Web Token configuration.");
    let children = node.children();
    children
        .scalar_node("value")?
        .info("JSON Web Token to use to publish to this hub.");
    children
        .scalar_node("provider")?
        .info("The ID of a service to call to provide the JSON Web Token.");
    children
        .scalar_node("factory")?
        .info("The ID of a service to call to create the JSON Web Token.");
    topics_node(
        &children,
        "publish",
        "A list of topics to allow publishing to when using the given factory to generate the JWT.",
    )?;
    topics_node(
        &children,
        "subscribe",
        "A list of topics to allow subscribing to when using the given factory to generate the JWT.",
    )?;

    forbid_together(&node, "jwt", "value", "provider")?;
    require_one_of(
        &node,
        "jwt",
        &["value", "provider", "factory", "secret", "jwks_uri"],
    )?;

    add_signing_nodes(node, "jwt")
}

/// `->arrayNode($name)->beforeNormalization()->castToArray()->end()
/// ->scalarPrototype()->end()->info($info)->end()`.
fn topics_node<P: Clone>(children: &NodeBuilder<P>, name: &str, info: &str) -> Result<(), Error> {
    let topics = children.array_node(name, None)?;
    topics.before_normalization().cast_to_array().end()?;
    topics.scalar_prototype()?;
    topics.info(info);
    Ok(())
}

/// `addSigningNodes($node, $name)`.
fn add_signing_nodes(node: ArrayNodeDefinition, name: &str) -> Result<ArrayNodeDefinition, Error> {
    forbid_together(&node, name, "secret", "jwks_uri")?;

    let children = node.children();
    children
        .scalar_node("secret")?
        .info("The JWT Secret to use.")
        .example("!ChangeMe!")?;
    children
        .scalar_node("passphrase")?
        .info("The JWT secret passphrase.")
        .default_value(Value::from(""))?;
    // no default: the two token factories name algorithms differently, so
    // the default depends on which one "secret"/"jwks_uri" selects. See
    // MercureExtension::registerTokenFactory().
    children.scalar_node("algorithm")?.info("The algorithm to use to sign the JWT. With \"secret\", one of LcobucciFactory::SIGN_ALGORITHMS (\"hmac.sha256\", the default). With \"jwks_uri\", a JWA name from WebTokenFactory::SIGN_ALGORITHMS (\"HS256\", the default).");
    children.scalar_node("jwks_uri")?.info("URL of a JSON Web Key Set (JWKS) to fetch the signing key from, instead of \"secret\". Requires \"protocol_version: 1.0\" and \"web-token/jwt-library\".");
    children.scalar_node("key_id")?.info("The \"kid\" of the key to select from \"jwks_uri\", required when the key set holds more than one matching key.");
    let claims = children
        .array_node("claims", None)?
        .use_attribute_as_key("name", true);
    claims.variable_prototype()?;
    claims.info("Additional claims for the JWT built when using \"secret\" or \"jwks_uri\", e.g. \"iss\"/\"sub\"/\"client_id\", required by RFC 9068 access tokens under \"protocol_version: 1.0\". \"aud\" defaults to this hub's \"public_url\" (or \"url\"), plus \"url\" for the publisher token, which is sent there: a 1.0 hub derives its expected audience from each request unless it pins its \"resource_identifier\".");

    Ok(node)
}

/// `requireOneOf($node, $name, ...$options)`.
fn require_one_of(
    node: &ArrayNodeDefinition,
    name: &str,
    options: &'static [&'static str],
) -> Result<(), Error> {
    let quoted: Vec<String> = options
        .iter()
        .map(|option| format!("\"{name}.{option}\""))
        .collect();
    let (last, first) = quoted
        .split_last()
        .map_or(("", &[][..]), |(last, first)| (last.as_str(), first));
    let message = format!(
        "You must specify at least one of {}, and {last}.",
        first.join(", ")
    );

    node.validate()
        .if_true_with(|v: &Value| !options.iter().any(|option| isset(v, &[option])))
        .then_invalid(message)
        .end()?;
    Ok(())
}

/// `forbidTogether($node, $name, $option, $otherOption)`.
fn forbid_together(
    node: &ArrayNodeDefinition,
    name: &str,
    option: &'static str,
    other_option: &'static str,
) -> Result<(), Error> {
    node.validate()
        .if_true_with(move |v: &Value| isset(v, &[option]) && isset(v, &[other_option]))
        .then_invalid(format!(
            "\"{name}.{option}\" and \"{name}.{other_option}\" cannot be used together."
        ))
        .end()?;
    Ok(())
}

/// `protocolVersionNode()`.
fn protocol_version_node() -> Result<EnumNodeDefinition, Error> {
    let node = EnumNodeDefinition::new("protocol_version");
    node.enum_fqcn(protocol_version::CLASS, protocol_version::enums())?;

    node.default_value(protocol_version::case(ProtocolVersion::V1))?;
    Ok(node.info("The Mercure protocol version spoken by this hub: \"1.0\" (default) or \"0.x\". Affects the default cookie name, the JWT claim shape built by \"jwt.secret\", and how the mercure() Twig function interprets matcher-typed topics."))
}
