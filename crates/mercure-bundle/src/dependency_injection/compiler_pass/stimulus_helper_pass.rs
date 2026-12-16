//! Registers a dynamic alias to use a service from `WebpackEncoreBundle` or
//! `StimulusBundle`.
//!
//! Depending on the version of symfony/ux-turbo installed, one of these
//! bundles will be available. PHP's `class_exists(Broadcaster::class)`
//! is the container's class registry here (see
//! [`crate::dependency_injection::mercure_extension`]).
//!
//! Upstream: symfony/mercure-bundle src/DependencyInjection/CompilerPass/StimulusHelperPass.php

use symfony_dependency_injection::alias::Alias;
use symfony_dependency_injection::compiler::CompilerPassInterface;
use symfony_dependency_injection::{ContainerBuilder, Result};

use crate::classes::TURBO_BROADCASTER;

/// `StimulusHelperPass::class`.
pub const CLASS: &str =
    "Symfony\\Bundle\\MercureBundle\\DependencyInjection\\CompilerPass\\StimulusHelperPass";

/// `final class StimulusHelperPass implements CompilerPassInterface`.
#[derive(Debug, Default, Clone, Copy)]
pub struct StimulusHelperPass;

impl CompilerPassInterface for StimulusHelperPass {
    fn class(&self) -> &str {
        CLASS
    }

    fn process(&mut self, container: &mut ContainerBuilder) -> Result<()> {
        if container
            .class_registry()
            .class(TURBO_BROADCASTER)
            .is_none()
        {
            return Ok(());
        }

        let id = if container.has_definition("webpack_encore.twig_stimulus_extension") {
            "webpack_encore.twig_stimulus_extension"
        } else {
            "stimulus.helper"
        };
        container.set_alias("turbo.mercure.stimulus_helper", Alias::new(id, false))?;
        Ok(())
    }
}
