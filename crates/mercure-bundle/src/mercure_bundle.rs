//! Port of `Symfony\Bundle\MercureBundle\MercureBundle`: the bundle, which
//! adds [`StimulusHelperPass`] and a pass that gives `Authorization` the
//! session cookie's lifetime, and has the `mercure` extension.
//!
//! PHP's `Bundle::createContainerExtension()` finds
//! `Symfony\Bundle\MercureBundle\DependencyInjection\MercureExtension` by
//! name; here the bundle returns it. Its path, `dirname(__DIR__)` of the
//! class file, is `vendor://symfony/mercure-bundle/src` (see
//! [`symfony_finder::embedded`]), whose `Resources/views` holds the
//! profiler panel (`@Mercure/Collector/mercure.html.twig`), copied in
//! this crate's `views/`.
//!
//! Upstream: symfony/mercure-bundle src/MercureBundle.php

#![expect(
    clippy::disallowed_types,
    reason = "the bundle's extension is shared (Arc), as the kernel and container hold it"
)]

use std::sync::Arc;

use php2rs_compatibility_tools::value::{Key, Value};
use symfony_dependency_injection::compiler::{CompilerPassInterface, Pass, PassType};
use symfony_dependency_injection::extension::ExtensionInterface;
use symfony_dependency_injection::{ContainerBuilder, Result};
use symfony_finder::embedded;
use symfony_http_kernel::bundle::{Bundle, BundleSubclass};

use crate::classes::AUTHORIZATION;
use crate::dependency_injection::compiler_pass::stimulus_helper_pass::StimulusHelperPass;
use crate::dependency_injection::mercure_extension::MercureExtension;

/// The package's `src/` directory, relative to the embedded vendor
/// directory.
const DIR: &str = "symfony/mercure-bundle/src";

/// The package's `src/Resources/views/` directory.
const VIEWS: &[(&str, &[u8])] = &[
    (
        "Collector/mercure.html.twig",
        include_bytes!("../views/Collector/mercure.html.twig"),
    ),
    (
        "Icon/mercure.svg",
        include_bytes!("../views/Icon/mercure.svg"),
    ),
];

/// `final class MercureBundle extends Bundle`.
#[derive(Debug, Default, Clone, Copy)]
pub struct MercureBundle;

impl MercureBundle {
    /// `MercureBundle::class`.
    pub const CLASS: &'static str = "Symfony\\Bundle\\MercureBundle\\MercureBundle";

    /// `new MercureBundle()`.
    #[must_use]
    pub fn new() -> Bundle<Self> {
        for (file, contents) in VIEWS {
            embedded::embed(&format!("{DIR}/Resources/views/{file}"), contents);
        }
        Bundle::new(Self::CLASS, Self).with_path(format!("vendor://{DIR}"))
    }
}

/// The anonymous pass of `build()`: `Authorization`'s cookie lifetime
/// defaults to the session cookie's.
#[derive(Debug, Default, Clone, Copy)]
struct AuthorizationCookieLifetimePass;

impl CompilerPassInterface for AuthorizationCookieLifetimePass {
    fn class(&self) -> &'static str {
        "Symfony\\Component\\DependencyInjection\\Compiler\\CompilerPassInterface@anonymous"
    }

    fn process(&mut self, container: &mut ContainerBuilder) -> Result<()> {
        if !container.has_definition(AUTHORIZATION) {
            return Ok(());
        }

        let definition = container.get_definition(AUTHORIZATION)?;
        if definition.argument(1)?.is_null() && container.has_parameter("session.storage.options") {
            let lifetime = match container.get_parameter("session.storage.options")? {
                Value::Array(options) => options
                    .get(&Key::from("cookie_lifetime"))
                    .cloned()
                    .unwrap_or_default(),
                _ => Value::Null,
            };
            definition.set_argument(1, lifetime);
        }
        Ok(())
    }
}

impl BundleSubclass for MercureBundle {
    fn file_name(&self) -> String {
        format!("vendor://{DIR}/MercureBundle.php")
    }

    fn build(_bundle: &Bundle<Self>, container: &mut ContainerBuilder) -> Result<()> {
        container.add_compiler_pass(
            Pass::new(StimulusHelperPass),
            PassType::BeforeOptimization,
            0,
        )?;

        container.add_compiler_pass(
            Pass::new(AuthorizationCookieLifetimePass),
            PassType::BeforeRemoving,
            0,
        )?;
        Ok(())
    }

    fn create_container_extension(
        _bundle: &Bundle<Self>,
    ) -> Result<Option<Arc<dyn ExtensionInterface>>> {
        Ok(Some(Arc::new(MercureExtension::default())))
    }
}
