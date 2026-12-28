//! `Symfony\Component\Mercure\ProtocolVersion` as a PHP enum: the cases
//! the configuration tree and the service definitions hold.
//!
//! PHP has one object per enum case, so `===` compares them. Here one
//! process-wide [`Registry`] makes the case objects once, and every
//! value of a case is a handle to the same object.
//!
//! Upstream: none

use std::sync::OnceLock;

use mercure::protocol_version::ProtocolVersion;
use php2rs_compatibility_tools::value::constants::Registry;
use php2rs_compatibility_tools::value::object::EnumCase;
use php2rs_compatibility_tools::value::{PhpObject, Value};

/// `ProtocolVersion::class`.
pub const CLASS: &str = "Symfony\\Component\\Mercure\\ProtocolVersion";

/// The enums the bundle's configuration knows: `ProtocolVersion`.
pub fn enums() -> &'static Registry {
    static ENUMS: OnceLock<Registry> = OnceLock::new();
    ENUMS.get_or_init(|| {
        let mut registry = Registry::empty();
        registry.define_enum(
            CLASS,
            vec![
                EnumCase::new(CLASS, "Legacy", Some(Value::from("0.x"))),
                EnumCase::new(CLASS, "V1", Some(Value::from("1.0"))),
            ],
        );
        registry
    })
}

/// The enum case of `version` (`ProtocolVersion::V1`, ...).
pub fn case(version: ProtocolVersion) -> Value {
    let name = match version {
        ProtocolVersion::Legacy => "Legacy",
        ProtocolVersion::V1 => "V1",
    };
    enums()
        .constant(&format!("{CLASS}::{name}"))
        .cloned()
        .unwrap_or_default()
}

/// The protocol version of an enum case value, `None` for any other
/// value.
pub fn from_case(value: &Value) -> Option<ProtocolVersion> {
    let case = value.as_object()?.downcast_ref::<EnumCase>()?;
    if !case.class().eq_ignore_ascii_case(CLASS) {
        return None;
    }
    match case.name() {
        "Legacy" => Some(ProtocolVersion::Legacy),
        "V1" => Some(ProtocolVersion::V1),
        _ => None,
    }
}
