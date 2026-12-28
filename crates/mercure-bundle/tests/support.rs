//! Helpers shared by the tests: the containers upstream's tests build.
//!
//! Upstream: none

#![expect(
    clippy::disallowed_types,
    reason = "the container takes its class registry as Arc, and a shared builder is Arc<Mutex>"
)]

use std::sync::Arc;

use mercure::hub_registry::HubRegistry;
use mercure_bundle::classes::HUB_REGISTRY;
use mercure_bundle::dependency_injection::mercure_extension::MercureExtension;
use mercure_bundle::service_objects::{hub_registry_of, register_classes};
use php2rs_compatibility_tools::value::{PhpArray, Value, base64};
use symfony_dependency_injection::class_metadata::{ClassMetadata, ClassRegistry};
use symfony_dependency_injection::extension::ExtensionInterface;
use symfony_dependency_injection::loader::{SharedContainer, lock, shared};
use symfony_dependency_injection::{ContainerBuilder, InvalidBehavior, ParameterBag};

/// `new ContainerBuilder(new ParameterBag($parameters))`, with the
/// bundle's classes registered.
pub fn container(parameters: &PhpArray) -> ContainerBuilder {
    let mut container =
        ContainerBuilder::with_parameter_bag(ParameterBag::new(parameters).unwrap());
    let mut registry = ClassRegistry::new();
    register_classes(&mut registry);
    // symfony/stopwatch is a dev requirement of upstream's tests.
    registry.add_class(ClassMetadata::class(
        "Symfony\\Component\\Stopwatch\\Stopwatch",
    ));
    container.set_class_registry(Arc::new(registry));
    container
}

/// `(new MercureExtension(...))->load(['mercure' => $config], $container)`.
pub fn load_into(
    extension: &MercureExtension,
    config: PhpArray,
    container: &mut ContainerBuilder,
) -> symfony_dependency_injection::Result<()> {
    extension.load(&[Value::Array(config)], container)
}

/// A container with `kernel.debug` and the extension loaded with
/// `config`.
pub fn load(config: PhpArray, debug: bool) -> ContainerBuilder {
    let mut container =
        container(&php2rs_compatibility_tools::value::php_array!["kernel.debug" => debug]);
    load_into(&MercureExtension::default(), config, &mut container).unwrap();
    container
}

/// `$container->getDefinition($id)->getArgument($index)`.
pub fn argument(
    container: &ContainerBuilder,
    id: &str,
    index: impl Into<symfony_dependency_injection::Index>,
) -> Value {
    container
        .get_definition(id)
        .unwrap()
        .argument(index)
        .unwrap()
}

/// `array_key_exists($alias, $container->getAliases())`.
pub fn has_alias(container: &ContainerBuilder, alias: &str) -> bool {
    container.get_aliases().contains_key(alias)
}

/// `$container->getDefinition(HubRegistry::class)->setPublic(true);
/// $container->compile(); $container->get(HubRegistry::class)`. The
/// builder is shared, as the lazy token factories resolve through it.
pub fn compiled_registry(mut container: ContainerBuilder) -> (HubRegistry, SharedContainer) {
    container
        .get_definition(HUB_REGISTRY)
        .unwrap()
        .set_public(true);
    container.compile(false).unwrap();
    let shared = shared(container);
    lock(&shared).set_shared(Arc::downgrade(&shared));
    let registry = lock(&shared)
        .get(HUB_REGISTRY, InvalidBehavior::Exception)
        .unwrap()
        .unwrap();
    // The lazy factories hold a weak handle: the caller keeps the
    // builder alive.
    (hub_registry_of(&registry).unwrap(), shared)
}

/// `json_decode(base64_decode(strtr(explode('.', $jwt)[1], '-_', '+/'),
/// true), true)['aud']`.
pub fn audience(jwt: &str) -> serde_json::Value {
    let payload = jwt
        .split('.')
        .nth(1)
        .unwrap()
        .replace('-', "+")
        .replace('_', "/");
    let padded = format!("{payload}{}", "=".repeat((4 - payload.len() % 4) % 4));
    let bytes = base64::decode_strict(padded.as_bytes()).unwrap();
    let claims: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    claims["aud"].clone()
}
