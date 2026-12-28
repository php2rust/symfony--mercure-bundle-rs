//! Upstream: symfony/mercure-bundle tests/MercureBundleTest.php

use mercure_bundle::classes::AUTHORIZATION;
use mercure_bundle::dependency_injection::mercure_extension::MercureExtension;
use mercure_bundle::mercure_bundle::MercureBundle;
use php2rs_compatibility_tools::value::{PhpArray, Value, php_array};
use symfony_dependency_injection::ContainerBuilder;
use symfony_dependency_injection::kernel::BundleInterface;

use crate::support::{argument, container, load_into};

/// The removing passes the upstream test filters out.
const FILTERED_PASSES: [&str; 3] = [
    "Symfony\\Component\\DependencyInjection\\Compiler\\RemoveUnusedDefinitionsPass",
    "Symfony\\Component\\DependencyInjection\\Compiler\\CheckExceptionOnInvalidReferenceBehaviorPass",
    "Symfony\\Component\\DependencyInjection\\Compiler\\InlineServiceDefinitionsPass",
];

/// `load()`, `build()`, the pass filter and `compile()` of both tests.
fn build_and_compile(config: PhpArray, parameters: &PhpArray) -> ContainerBuilder {
    let mut container = container(parameters);
    load_into(&MercureExtension::default(), config, &mut container).unwrap();
    MercureBundle::new().build(&mut container).unwrap();

    // prevent unused services removal/inlining and missing optional services errors
    let pass_config = container.get_compiler_pass_config();
    let passes = pass_config
        .get_removing_passes()
        .into_iter()
        .filter(|pass| !FILTERED_PASSES.contains(&pass.class().as_str()))
        .collect();
    pass_config.set_removing_passes(passes);

    container.compile(false).unwrap();
    container
}

#[test]
fn testBuildSetsAuthorizationCookieLifetime() {
    let config = php_array![
        "hubs" => php_array![
            "default" => php_array![
                "url" => "https://demo.mercure.rocks/hub",
                "jwt" => "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.e30.HB0k08BaV8KlLZ3EafCRlTDGbkd9qdznCzJQ_l8ELTU",
            ],
        ],
    ];

    let container = build_and_compile(
        config,
        &php_array![
            "kernel.debug" => false,
            "session.storage.options" => php_array!["cookie_lifetime" => 60],
        ],
    );

    assert!(argument(&container, AUTHORIZATION, 1).identical(&Value::from(60)));
}

#[test]
fn testBuildSkipsSettingAuthorizationCookieLifetimeIfNotWired() {
    let config = php_array!["hubs" => PhpArray::new()];

    let container = build_and_compile(config, &php_array!["kernel.debug" => false]);

    assert!(!container.has_definition(AUTHORIZATION));
}
