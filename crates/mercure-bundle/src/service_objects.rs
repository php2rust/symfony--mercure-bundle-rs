//! The bundle's services as PHP objects, and their constructors.
//!
//! A container made by symfony-rs's `ContainerBuilder` holds PHP values;
//! the Mercure services are Rust objects of symfony--mercure-rs. Each
//! wrapper here is a PHP object of the service's class that holds the
//! Rust object ([`hub_of`], [`token_factory_of`], ...), and
//! [`register_classes`] declares the constructors and static factories
//! the extension's definitions name (`HubFactory::create()`,
//! `new LcobucciFactory(...)`, ...).
//!
//! A value that is not one of these wrappers but has the method (the lazy
//! `TokenFactoryInterface` adapter of a `.lazy.*` service, a user
//! service) is called through its PHP method.
//!
//! Upstream: none

#![expect(
    clippy::disallowed_types,
    reason = "hubs, token factories and providers are shared services (Arc), as in PHP; Twig shares its extensions (Rc)"
)]

use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;
use std::{fmt, iter};

use mercure::authorization::Authorization;
use mercure::debug::traceable_hub::TraceableHub;
use mercure::discovery::Discovery;
use mercure::event_subscriber::set_cookie_subscriber::SetCookieSubscriber;
use mercure::http::SharedHttpClient;
use mercure::hub::Hub;
use mercure::hub_interface::SharedHub;
use mercure::hub_registry::HubRegistry;
use mercure::jwt::callable_token_provider::CallableTokenProvider;
use mercure::jwt::default_claims_token_factory::DefaultClaimsTokenFactory;
use mercure::jwt::factory_token_provider::FactoryTokenProvider;
use mercure::jwt::lcobucci_factory::LcobucciFactory;
use mercure::jwt::static_token_provider::StaticTokenProvider;
use mercure::jwt::token_factory_interface::{SharedTokenFactory, TokenFactoryInterface};
use mercure::jwt::token_provider_interface::{SharedTokenProvider, TokenProviderInterface};
use mercure::jwt::web_token_factory::WebTokenFactory;
use mercure::messenger::update_handler::{Target, UpdateHandler};
use mercure::twig::mercure_extension::MercureExtension as TwigMercureExtension;
use mercure::update::Update;
use mercure::{Error as MercureError, Grant, ProtocolVersion};
#[cfg(feature = "notifier")]
use mercure_notifier::MercureTransportFactory;
use php2rs_compatibility_tools::value::value::Thrown;
use php2rs_compatibility_tools::value::{PhpArray, PhpObject, Value};
use symfony_dependency_injection::Result as DiResult;
use symfony_dependency_injection::argument::RewindableGenerator;
use symfony_dependency_injection::class_metadata::{
    ClassMetadata, ClassRegistry, MethodMetadata, ParameterMetadata,
};
#[cfg(feature = "security-http")]
use symfony_dependency_injection::closure::Closure;
use symfony_dependency_injection::exception::{Error as DiError, ErrorKind};
use symfony_dependency_injection::object::downcast;
use symfony_dependency_injection::service_object::call_method;
use symfony_event_dispatcher::dependency_injection::CallableObject;
use symfony_http_client::dependency_injection::services::HttpClientObject;
use symfony_http_foundation::request_stack_object::RequestStackObject;
use symfony_http_kernel::debug::services::StopwatchObject;
use symfony_http_kernel::profiler::collector::collector;
use symfony_http_kernel::profiler::services::{
    COLLECTOR, collector_value, register_collector_class,
};
#[cfg(feature = "notifier")]
use symfony_notifier::dependency_injection::{
    TRANSPORT_FACTORY_INTERFACE, dispatcher_argument, transport_factory_value,
};
use symfony_twig_bridge::service::ExtensionObject;
use twig::extension::Extension;

use crate::classes::{
    AUTHORIZATION, CALLABLE_TOKEN_PROVIDER, DEFAULT_CLAIMS_TOKEN_FACTORY, DISCOVERY,
    FACTORY_TOKEN_PROVIDER, FRANKEN_PHP_HUB, GRANT, HUB, HUB_INTERFACE, HUB_REGISTRY,
    LCOBUCCI_FACTORY, REMOTE_HUB_INTERFACE, SET_COOKIE_SUBSCRIBER, STATIC_TOKEN_PROVIDER,
    TOKEN_FACTORY_INTERFACE, TOKEN_PROVIDER_INTERFACE, TRACEABLE_HUB, TWIG_MERCURE_EXTENSION,
    UPDATE_HANDLER, WEB_TOKEN_FACTORY,
};
use crate::data_collector::mercure_data_collector::{
    CLASS as MERCURE_DATA_COLLECTOR, MercureDataCollector,
};
#[cfg(feature = "security-http")]
use crate::event_listener::clear_subscriber_cookie_on_logout_listener::{
    CLASS as CLEAR_COOKIE_LISTENER, ClearSubscriberCookieOnLogoutListener,
};
use crate::hub_factory::{self, CLASS as HUB_FACTORY, HubArguments};
use crate::protocol_version::{case, from_case};

/// `Symfony\Contracts\Service\ResetInterface`.
const RESET_INTERFACE: &str = "Symfony\\Contracts\\Service\\ResetInterface";

/// `Symfony\Component\EventDispatcher\EventSubscriberInterface`.
const EVENT_SUBSCRIBER_INTERFACE: &str =
    "Symfony\\Component\\EventDispatcher\\EventSubscriberInterface";

/// `Symfony\Component\Mercure\Exception\InvalidArgumentException`.
#[cfg(feature = "security-http")]
const INVALID_ARGUMENT_EXCEPTION: &str =
    "Symfony\\Component\\Mercure\\Exception\\InvalidArgumentException";

/// A Mercure exception as the container's error.
fn di_error(error: &MercureError) -> DiError {
    DiError::new(ErrorKind::Other(error.class().to_owned()), error.message())
}

/// A Mercure exception as a thrown PHP exception.
fn thrown(error: &MercureError) -> Thrown {
    Thrown::new(error.class(), error.message(), 0)
}

/// A container error as a Mercure exception of the same class.
fn mercure_error(error: &DiError) -> MercureError {
    MercureError::with_class(error.class(), Vec::new(), error.message(), None)
}

/// `$value instanceof $class`, by the classes the object says it has.
fn is_a(class: &str, wanted: &[&str], asked: &str) -> bool {
    let asked = asked.trim_start_matches('\\');
    class.eq_ignore_ascii_case(asked) || wanted.iter().any(|c| c.eq_ignore_ascii_case(asked))
}

/// A `TypeError` of argument `#position` of `$class::$method()`.
fn type_error(
    class: &str,
    method: &str,
    position: i64,
    name: &str,
    types: &str,
    value: &Value,
) -> DiError {
    DiError::new(
        ErrorKind::Other("TypeError".to_owned()),
        format!(
            "{class}::{method}(): Argument #{position} (${name}) must be of type {types}, {} given",
            value.debug_type()
        ),
    )
}

/// The arguments of one call, read by position.
struct Arguments<'a> {
    class: &'a str,
    method: &'a str,
    values: Vec<Value>,
}

impl<'a> Arguments<'a> {
    fn new(class: &'a str, method: &'a str, arguments: &PhpArray) -> Self {
        Self {
            class,
            method,
            values: arguments.values().cloned().collect(),
        }
    }

    /// Argument `index` (0-based); `None` when it was not passed.
    fn get(&self, index: usize) -> Option<&Value> {
        self.values.get(index)
    }

    fn error(&self, index: usize, name: &str, types: &str, value: &Value) -> DiError {
        let position = i64::try_from(index).map_or(i64::MAX, |i| i + 1);
        type_error(self.class, self.method, position, name, types, value)
    }

    /// A `string` argument (`default` when not passed).
    fn string(&self, index: usize, name: &str, default: Option<&str>) -> DiResult<String> {
        match (self.get(index), default) {
            (None, Some(default)) => Ok(default.to_owned()),
            (Some(Value::String(s)), _) => Ok(s.to_string_lossy().into_owned()),
            (Some(value), _) => Err(self.error(index, name, "string", value)),
            (None, None) => Err(self.error(index, name, "string", &Value::Null)),
        }
    }

    /// A `?string` argument.
    fn optional_string(&self, index: usize, name: &str) -> DiResult<Option<String>> {
        match self.get(index) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) => Ok(Some(s.to_string_lossy().into_owned())),
            Some(value) => Err(self.error(index, name, "?string", value)),
        }
    }

    /// A `?int` argument (`default` when not passed).
    fn optional_int(
        &self,
        index: usize,
        name: &str,
        default: Option<i64>,
    ) -> DiResult<Option<i64>> {
        match self.get(index) {
            None => Ok(default),
            Some(Value::Null) => Ok(None),
            Some(Value::Int(i)) => Ok(Some(*i)),
            Some(value) => Err(self.error(index, name, "?int", value)),
        }
    }

    /// An `array` argument (empty when not passed).
    fn array(&self, index: usize, name: &str) -> DiResult<PhpArray> {
        match self.get(index) {
            None => Ok(PhpArray::new()),
            Some(Value::Array(array)) => Ok(array.clone()),
            Some(value) => Err(self.error(index, name, "array", value)),
        }
    }

    /// A `ProtocolVersion` argument (`default` when not passed).
    fn protocol_version(
        &self,
        index: usize,
        name: &str,
        default: Option<ProtocolVersion>,
    ) -> DiResult<ProtocolVersion> {
        self.get(index).map_or_else(
            || default.ok_or_else(|| self.error(index, name, PROTOCOL_VERSION, &Value::Null)),
            |value| {
                from_case(value).ok_or_else(|| self.error(index, name, PROTOCOL_VERSION, value))
            },
        )
    }

    /// A `TokenFactoryInterface` argument (`?` when `nullable`).
    fn token_factory(
        &self,
        index: usize,
        name: &str,
        nullable: bool,
    ) -> DiResult<Option<SharedTokenFactory>> {
        let value = self.get(index).cloned().unwrap_or_default();
        if value.is_null() && nullable {
            return Ok(None);
        }
        token_factory_of(&value).map(Some).ok_or_else(|| {
            let types = if nullable {
                format!("?{TOKEN_FACTORY_INTERFACE}")
            } else {
                TOKEN_FACTORY_INTERFACE.to_owned()
            };
            self.error(index, name, &types, &value)
        })
    }

    /// A `Grant[]` argument.
    fn grants(&self, index: usize, name: &str) -> DiResult<Vec<Grant>> {
        self.array(index, name)?
            .values()
            .map(|grant| grant_of(grant).ok_or_else(|| self.error(index, name, "array", grant)))
            .collect()
    }
}

// `ProtocolVersion::class`.
use crate::protocol_version::CLASS as PROTOCOL_VERSION;

// ----- hubs -----

/// A hub service: an object of `Hub`, `FrankenPhpHub` or `TraceableHub`.
#[derive(Debug, Clone)]
pub struct HubObject {
    class: &'static str,
    hub: SharedHub,
    traceable: Option<Arc<TraceableHub>>,
}

impl HubObject {
    /// The object of `hub`, of class `class`.
    pub fn value(class: &'static str, hub: SharedHub) -> Value {
        Value::Object(Arc::new(Self {
            class,
            hub,
            traceable: None,
        }))
    }

    /// The object of a traceable hub.
    pub fn traceable_value(hub: Arc<TraceableHub>) -> Value {
        Value::Object(Arc::new(Self {
            class: TRACEABLE_HUB,
            hub: Arc::clone(&hub) as SharedHub,
            traceable: Some(hub),
        }))
    }
}

/// The hub a PHP value holds.
pub fn hub_of(value: &Value) -> Option<SharedHub> {
    value
        .as_object()?
        .downcast_ref::<HubObject>()
        .map(|object| Arc::clone(&object.hub))
}

/// The traceable hub a PHP value holds.
pub fn traceable_hub_of(value: &Value) -> Option<Arc<TraceableHub>> {
    value
        .as_object()?
        .downcast_ref::<HubObject>()?
        .traceable
        .clone()
}

impl PhpObject for HubObject {
    fn class(&self) -> &str {
        self.class
    }

    fn properties(&self) -> PhpArray {
        PhpArray::new()
    }

    fn instance_of(&self, class: &str) -> bool {
        let mut parents = vec![HUB_INTERFACE];
        if self.hub.as_remote().is_some() {
            parents.push(REMOTE_HUB_INTERFACE);
        }
        if self.traceable.is_some() {
            parents.push(RESET_INTERFACE);
        }
        is_a(self.class, &parents, class)
    }

    fn methods(&self) -> Vec<String> {
        let mut methods = vec![
            "getPublicUrl",
            "getFactory",
            "getProtocolVersion",
            "getCookieName",
        ];
        if self.hub.as_remote().is_some() {
            methods.push("getUrl");
        }
        if self.hub.provider_method().is_some() {
            methods.push("getProvider");
        }
        if self.traceable.is_some() {
            methods.push("reset");
        }
        methods.into_iter().map(str::to_owned).collect()
    }

    fn call_method(&self, name: &str, _arguments: &[Value]) -> Option<Result<Value, Thrown>> {
        Some(match name.to_ascii_lowercase().as_str() {
            "getpublicurl" => Ok(Value::from(self.hub.public_url())),
            "getfactory" => Ok(self.hub.factory().map_or(Value::Null, |factory| {
                TokenFactoryObject::value(TOKEN_FACTORY_INTERFACE, factory)
            })),
            "getprotocolversion" => Ok(case(self.hub.protocol_version())),
            "getcookiename" => Ok(Value::from(self.hub.cookie_name())),
            "geturl" => self
                .hub
                .as_remote()?
                .url()
                .map(Value::from)
                .map_err(|e| thrown(&e)),
            "getprovider" => self.hub.provider_method()?.map_or_else(
                |e| Err(thrown(&e)),
                |provider| {
                    Ok(TokenProviderObject::value(
                        TOKEN_PROVIDER_INTERFACE,
                        provider,
                    ))
                },
            ),
            "reset" => {
                self.traceable.as_ref()?.reset();
                Ok(Value::Null)
            }
            _ => return None,
        })
    }
}

/// The hub registry service.
#[derive(Debug, Clone)]
pub struct HubRegistryObject(pub HubRegistry);

/// The hub registry a PHP value holds.
pub fn hub_registry_of(value: &Value) -> Option<HubRegistry> {
    value
        .as_object()?
        .downcast_ref::<HubRegistryObject>()
        .map(|object| object.0.clone())
}

impl PhpObject for HubRegistryObject {
    fn class(&self) -> &str {
        HUB_REGISTRY
    }

    fn properties(&self) -> PhpArray {
        PhpArray::new()
    }
}

// ----- authorization, cookies and the Twig extension -----

/// The `Authorization` service.
#[derive(Debug, Clone)]
pub struct AuthorizationObject(pub Authorization);

/// The authorization helper a PHP value holds.
pub fn authorization_of(value: &Value) -> Option<Authorization> {
    value
        .as_object()?
        .downcast_ref::<AuthorizationObject>()
        .map(|object| object.0.clone())
}

impl PhpObject for AuthorizationObject {
    fn class(&self) -> &str {
        AUTHORIZATION
    }

    fn properties(&self) -> PhpArray {
        PhpArray::new()
    }
}

/// `new Authorization($registry, $cookieLifetime, $cookieSameSite)`.
fn new_authorization(arguments: &PhpArray) -> DiResult<Value> {
    let arguments = Arguments::new(AUTHORIZATION, "__construct", arguments);
    let registry_value = arguments.get(0).cloned().unwrap_or_default();
    let registry = hub_registry_of(&registry_value)
        .ok_or_else(|| arguments.error(0, "registry", HUB_REGISTRY, &registry_value))?;
    let cookie_lifetime = arguments.optional_int(1, "cookieLifetime", None)?;
    // `?string $cookieSameSite = Cookie::SAMESITE_STRICT`.
    let cookie_same_site = match arguments.get(2) {
        None => Some(SAMESITE_STRICT.to_owned()),
        Some(_) => arguments.optional_string(2, "cookieSameSite")?,
    };
    Ok(Value::new_object(AuthorizationObject(
        Authorization::with_options(registry, cookie_lifetime, cookie_same_site),
    )))
}

/// The `Discovery` service.
#[derive(Debug, Clone)]
pub struct DiscoveryObject(pub Discovery);

/// The discovery helper a PHP value holds.
pub fn discovery_of(value: &Value) -> Option<Discovery> {
    value
        .as_object()?
        .downcast_ref::<DiscoveryObject>()
        .map(|object| object.0.clone())
}

impl PhpObject for DiscoveryObject {
    fn class(&self) -> &str {
        DISCOVERY
    }

    fn properties(&self) -> PhpArray {
        PhpArray::new()
    }
}

/// `new Discovery($registry)`.
fn new_discovery(arguments: &PhpArray) -> DiResult<Value> {
    let arguments = Arguments::new(DISCOVERY, "__construct", arguments);
    let registry_value = arguments.get(0).cloned().unwrap_or_default();
    let registry = hub_registry_of(&registry_value)
        .ok_or_else(|| arguments.error(0, "registry", HUB_REGISTRY, &registry_value))?;
    Ok(Value::new_object(DiscoveryObject(Discovery::new(registry))))
}

/// The message handler of a hub: Messenger calls its `__invoke()` with an
/// `Update`.
#[derive(Debug, Clone)]
struct UpdateHandlerObject(UpdateHandler);

impl PhpObject for UpdateHandlerObject {
    fn class(&self) -> &str {
        UPDATE_HANDLER
    }

    fn properties(&self) -> PhpArray {
        PhpArray::new()
    }

    fn methods(&self) -> Vec<String> {
        vec!["__invoke".to_owned()]
    }

    fn call_method(&self, name: &str, arguments: &[Value]) -> Option<Result<Value, Thrown>> {
        if !name.eq_ignore_ascii_case("__invoke") {
            return None;
        }
        let update = arguments.first().cloned().unwrap_or_default();
        Some(
            update
                .as_object()
                .and_then(|object| object.downcast_ref::<Update>())
                .map_or_else(
                    || {
                        Err(Thrown::new(
                            "TypeError",
                            format!(
                                "{UPDATE_HANDLER}::__invoke(): Argument #1 ($update) must be of type Symfony\\Component\\Mercure\\Update, {} given",
                                update.debug_type()
                            ),
                            0,
                        ))
                    },
                    |update| self.0.call(update).map(Value::from).map_err(|e| thrown(&e)),
                ),
        )
    }
}

/// `new UpdateHandler($hub)`.
fn new_update_handler(arguments: &PhpArray) -> DiResult<Value> {
    let arguments = Arguments::new(UPDATE_HANDLER, "__construct", arguments);
    let hub_value = arguments.get(0).cloned().unwrap_or_default();
    let hub = hub_of(&hub_value).ok_or_else(|| {
        arguments.error(
            0,
            "hub",
            &format!("{HUB_INTERFACE}|Symfony\\Component\\Mercure\\PublisherInterface"),
            &hub_value,
        )
    })?;
    Ok(Value::new_object(UpdateHandlerObject(UpdateHandler::new(
        Target::Hub(hub),
    ))))
}

/// `new MercureDataCollector($hubs)`: the hubs are an iterable of the
/// traceable hub services, by name.
fn new_mercure_data_collector(arguments: &PhpArray) -> DiResult<Value> {
    let arguments = Arguments::new(MERCURE_DATA_COLLECTOR, "__construct", arguments);
    let hubs_value = arguments.get(0).cloned().unwrap_or_default();
    let hubs: Vec<(Value, Value)> = match &hubs_value {
        Value::Array(hubs) => hubs
            .iter()
            .map(|(key, hub)| (key.to_value(), hub.clone()))
            .collect(),
        value => downcast::<RewindableGenerator>(value)
            .ok_or_else(|| arguments.error(0, "hubs", "Traversable|array", value))?
            .get_iterator()
            .collect::<DiResult<_>>()?,
    };
    let mut traceable = Vec::with_capacity(hubs.len());
    for (key, hub) in &hubs {
        let name = key.to_php_string();
        let name = name.map_or_else(String::new, |s| s.to_string_lossy().into_owned());
        let hub =
            traceable_hub_of(hub).ok_or_else(|| arguments.error(0, "hubs", TRACEABLE_HUB, hub))?;
        traceable.push((name, hub));
    }
    Ok(collector_value(
        MERCURE_DATA_COLLECTOR,
        collector(Box::new(MercureDataCollector::new(traceable))),
        COLLECTOR,
        Vec::new(),
        None,
    ))
}

/// `Cookie::SAMESITE_STRICT`.
const SAMESITE_STRICT: &str = "strict";

/// `new SetCookieSubscriber()`.
#[expect(
    clippy::unnecessary_wraps,
    reason = "the signature of a class constructor"
)]
fn new_set_cookie_subscriber(_arguments: &PhpArray) -> DiResult<Value> {
    Ok(CallableObject::subscriber(Arc::new(SetCookieSubscriber)).into_value())
}

/// The error of a service closure, as the exception PHP's `catch` sees.
#[cfg(feature = "security-http")]
fn closure_error(error: &DiError) -> MercureError {
    let parents: &[&str] = if error.class() == INVALID_ARGUMENT_EXCEPTION {
        &[
            "Symfony\\Component\\Mercure\\Exception\\ExceptionInterface",
            "InvalidArgumentException",
            "LogicException",
        ]
    } else {
        &["InvalidArgumentException", "LogicException"]
    };
    let parents = parents
        .iter()
        .filter(|parent| error.class() == INVALID_ARGUMENT_EXCEPTION || error.instance_of(parent))
        .map(|&parent| parent.to_owned())
        .collect();
    MercureError::with_class(error.class(), parents, error.message(), None)
}

/// `new ClearSubscriberCookieOnLogoutListener($hubs, $authorization)`.
#[cfg(feature = "security-http")]
fn new_clear_subscriber_cookie_on_logout_listener(arguments: &PhpArray) -> DiResult<Value> {
    /// The service `closure` gives, read by `read`.
    fn service<T>(
        closure: &Closure,
        class: &str,
        read: fn(&Value) -> Option<T>,
    ) -> mercure::Result<T> {
        let value = closure.invoke(&[]).map_err(|e| closure_error(&e))?;
        read(&value).ok_or_else(|| {
            MercureError::with_class(
                "TypeError",
                Vec::new(),
                format!(
                    "{{closure}}(): Return value must be of type {class}, {} returned",
                    value.debug_type()
                ),
                None,
            )
        })
    }

    let arguments = Arguments::new(CLEAR_COOKIE_LISTENER, "__construct", arguments);
    let closure = |index, name| {
        let value = arguments.get(index).cloned().unwrap_or_default();
        Closure::from_value(&value)
            .cloned()
            .ok_or_else(|| arguments.error(index, name, "Closure", &value))
    };
    let hubs = closure(0, "hubs")?;
    let authorization = closure(1, "authorization")?;
    let listener = ClearSubscriberCookieOnLogoutListener::new(
        Box::new(move || service(&hubs, HUB_REGISTRY, hub_registry_of)),
        Box::new(move || service(&authorization, AUTHORIZATION, authorization_of)),
    );
    Ok(CallableObject::new(Arc::new(listener)).into_value())
}

/// `new MercureExtension($hubRegistry, $authorization, $requestStack)`
/// of the Twig integration: an extension of each environment that adds
/// it, on the shared registry and helpers.
fn new_twig_mercure_extension(arguments: &PhpArray) -> DiResult<Value> {
    let arguments = Arguments::new(TWIG_MERCURE_EXTENSION, "__construct", arguments);
    let registry_value = arguments.get(0).cloned().unwrap_or_default();
    let registry = hub_registry_of(&registry_value)
        .ok_or_else(|| arguments.error(0, "hubRegistry", HUB_REGISTRY, &registry_value))?;
    let authorization = match arguments.get(1) {
        None | Some(Value::Null) => None,
        Some(value) => Some(authorization_of(value).ok_or_else(|| {
            arguments.error(1, "authorization", &format!("?{AUTHORIZATION}"), value)
        })?),
    };
    let request_stack = match arguments.get(2) {
        None | Some(Value::Null) => None,
        Some(value) => Some(RequestStackObject::stack(value).ok_or_else(|| {
            arguments.error(2, "requestStack", &format!("?{REQUEST_STACK}"), value)
        })?),
    };
    Ok(ExtensionObject::value(TWIG_MERCURE_EXTENSION, move || {
        let extension: Rc<dyn Extension> = Rc::new(TwigMercureExtension::new(
            registry.clone(),
            authorization.clone(),
            request_stack.clone(),
        ));
        Ok(extension)
    }))
}

/// `RequestStack::class`.
const REQUEST_STACK: &str = "Symfony\\Component\\HttpFoundation\\RequestStack";

// ----- token factories and providers -----

/// A token factory service.
#[derive(Debug, Clone)]
pub struct TokenFactoryObject {
    class: &'static str,
    factory: SharedTokenFactory,
}

impl TokenFactoryObject {
    /// The object of `factory`, of class `class`.
    pub fn value(class: &'static str, factory: SharedTokenFactory) -> Value {
        Value::Object(Arc::new(Self { class, factory }))
    }
}

impl PhpObject for TokenFactoryObject {
    fn class(&self) -> &str {
        self.class
    }

    fn properties(&self) -> PhpArray {
        PhpArray::new()
    }

    fn instance_of(&self, class: &str) -> bool {
        is_a(self.class, &[TOKEN_FACTORY_INTERFACE], class)
    }

    fn methods(&self) -> Vec<String> {
        vec!["create".to_owned()]
    }

    fn call_method(&self, name: &str, arguments: &[Value]) -> Option<Result<Value, Thrown>> {
        if !name.eq_ignore_ascii_case("create") {
            return None;
        }
        let grants = match arguments.first() {
            None => PhpArray::new(),
            Some(Value::Array(grants)) => grants.clone(),
            Some(other) => {
                return Some(Err(Thrown::new(
                    "TypeError",
                    format!(
                        "{}::create(): Argument #1 ($grants) must be of type array, {} given",
                        self.class,
                        other.debug_type()
                    ),
                    0,
                )));
            }
        };
        let claims = match arguments.get(1) {
            Some(Value::Array(claims)) => claims.clone(),
            _ => PhpArray::new(),
        };
        let typed: Option<Vec<Grant>> = grants.values().map(grant_of).collect();
        let token = typed.map_or_else(
            || self.factory.create_from_array(&grants, &claims),
            |typed| self.factory.create(&typed, &claims),
        );
        Some(token.map(Value::from).map_err(|e| thrown(&e)))
    }
}

/// A token factory that is a PHP object with a `create()` method.
struct ValueTokenFactory(Value);

impl fmt::Debug for ValueTokenFactory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("ValueTokenFactory").finish_non_exhaustive()
    }
}

impl TokenFactoryInterface for ValueTokenFactory {
    fn create(&self, grants: &[Grant], additional_claims: &PhpArray) -> mercure::Result<String> {
        let grants = PhpArray::list(grants.iter().cloned().map(GrantObject::value));
        self.create_from_array(&grants, additional_claims)
    }

    fn create_from_array(
        &self,
        grants: &PhpArray,
        additional_claims: &PhpArray,
    ) -> mercure::Result<String> {
        let token = call_method(
            &self.0,
            "create",
            &[
                Value::Array(grants.clone()),
                Value::Array(additional_claims.clone()),
            ],
        )
        .map_err(|e| mercure_error(&e))?;
        Ok(token
            .to_php_string()
            .map_or_else(String::new, |s| s.to_string_lossy().into_owned()))
    }
}

/// The token factory a PHP value holds or is.
pub fn token_factory_of(value: &Value) -> Option<SharedTokenFactory> {
    let object = value.as_object()?;
    if let Some(factory) = object.downcast_ref::<TokenFactoryObject>() {
        return Some(Arc::clone(&factory.factory));
    }
    object
        .instance_of(TOKEN_FACTORY_INTERFACE)
        .then(|| Arc::new(ValueTokenFactory(value.clone())) as SharedTokenFactory)
}

/// A token provider service.
#[derive(Debug, Clone)]
pub struct TokenProviderObject {
    class: &'static str,
    provider: SharedTokenProvider,
}

impl TokenProviderObject {
    /// The object of `provider`, of class `class`.
    pub fn value(class: &'static str, provider: SharedTokenProvider) -> Value {
        Value::Object(Arc::new(Self { class, provider }))
    }
}

impl PhpObject for TokenProviderObject {
    fn class(&self) -> &str {
        self.class
    }

    fn properties(&self) -> PhpArray {
        PhpArray::new()
    }

    fn instance_of(&self, class: &str) -> bool {
        is_a(self.class, &[TOKEN_PROVIDER_INTERFACE], class)
    }

    fn methods(&self) -> Vec<String> {
        vec!["getJwt".to_owned()]
    }

    fn call_method(&self, name: &str, _arguments: &[Value]) -> Option<Result<Value, Thrown>> {
        name.eq_ignore_ascii_case("getJwt").then(|| {
            self.provider
                .get_jwt()
                .map(Value::from)
                .map_err(|e| thrown(&e))
        })
    }
}

/// A token provider that is a PHP object with a `getJwt()` method.
struct ValueTokenProvider(Value);

impl fmt::Debug for ValueTokenProvider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("ValueTokenProvider").finish_non_exhaustive()
    }
}

impl TokenProviderInterface for ValueTokenProvider {
    fn get_jwt(&self) -> mercure::Result<String> {
        let token = call_method(&self.0, "getJwt", &[]).map_err(|e| mercure_error(&e))?;
        Ok(token
            .to_php_string()
            .map_or_else(String::new, |s| s.to_string_lossy().into_owned()))
    }
}

/// The token provider a PHP value holds or is.
pub fn token_provider_of(value: &Value) -> Option<SharedTokenProvider> {
    let object = value.as_object()?;
    if let Some(provider) = object.downcast_ref::<TokenProviderObject>() {
        return Some(Arc::clone(&provider.provider));
    }
    object
        .instance_of(TOKEN_PROVIDER_INTERFACE)
        .then(|| Arc::new(ValueTokenProvider(value.clone())) as SharedTokenProvider)
}

/// A `Grant` object.
#[derive(Debug, Clone)]
pub struct GrantObject(pub Grant);

impl GrantObject {
    /// The object of `grant`.
    pub fn value(grant: Grant) -> Value {
        Value::Object(Arc::new(Self(grant)))
    }
}

/// The grant a PHP value holds.
pub fn grant_of(value: &Value) -> Option<Grant> {
    value
        .as_object()?
        .downcast_ref::<GrantObject>()
        .map(|object| object.0.clone())
}

impl PhpObject for GrantObject {
    fn class(&self) -> &str {
        GRANT
    }

    fn properties(&self) -> PhpArray {
        let mut properties = PhpArray::new();
        properties.insert(
            "actions",
            Value::Array(PhpArray::list(
                self.0.actions.iter().map(|a| Value::from(a.as_str())),
            )),
        );
        properties.insert("topics", Value::Array(self.0.topics.clone()));
        properties.insert("payload", self.0.payload.clone());
        properties
    }
}

// ----- constructors -----

/// `new StaticTokenProvider($token)`.
fn new_static_token_provider(arguments: &PhpArray) -> DiResult<Value> {
    let arguments = Arguments::new(STATIC_TOKEN_PROVIDER, "__construct", arguments);
    let token = arguments.string(0, "token", None)?;
    Ok(TokenProviderObject::value(
        STATIC_TOKEN_PROVIDER,
        Arc::new(StaticTokenProvider::new(token)),
    ))
}

/// `new CallableTokenProvider($jwtProvider)`.
#[expect(
    clippy::unnecessary_wraps,
    reason = "every registered constructor returns a Result"
)]
fn new_callable_token_provider(arguments: &PhpArray) -> DiResult<Value> {
    let callable = arguments.values().next().cloned().unwrap_or_default();
    let provider = CallableTokenProvider::new(move || {
        let token = call_method(&callable, "__invoke", &[]).map_err(|e| mercure_error(&e))?;
        Ok(token
            .to_php_string()
            .map_or_else(String::new, |s| s.to_string_lossy().into_owned()))
    });
    Ok(TokenProviderObject::value(
        CALLABLE_TOKEN_PROVIDER,
        Arc::new(provider),
    ))
}

/// `new FactoryTokenProvider($factory, $grants, $additionalClaims)`.
fn new_factory_token_provider(arguments: &PhpArray) -> DiResult<Value> {
    let arguments = Arguments::new(FACTORY_TOKEN_PROVIDER, "__construct", arguments);
    let factory = arguments
        .token_factory(0, "factory", false)?
        .ok_or_else(|| arguments.error(0, "factory", TOKEN_FACTORY_INTERFACE, &Value::Null))?;
    let grants = arguments.grants(1, "grants")?;
    let claims = arguments.array(2, "additionalClaims")?;
    Ok(TokenProviderObject::value(
        FACTORY_TOKEN_PROVIDER,
        Arc::new(FactoryTokenProvider::new(factory, grants, claims)),
    ))
}

/// `new LcobucciFactory($secret, $algorithm, $jwtLifetime, $passphrase,
/// $protocolVersion)`.
fn new_lcobucci_factory(arguments: &PhpArray) -> DiResult<Value> {
    let arguments = Arguments::new(LCOBUCCI_FACTORY, "__construct", arguments);
    let secret = arguments.string(0, "secret", None)?;
    let algorithm = arguments.string(1, "algorithm", Some("hmac.sha256"))?;
    let lifetime = arguments.optional_int(2, "jwtLifetime", Some(0))?;
    let passphrase = arguments.string(3, "passphrase", Some(""))?;
    let protocol_version =
        arguments.protocol_version(4, "protocolVersion", Some(ProtocolVersion::V1))?;
    let factory =
        LcobucciFactory::new(&secret, &algorithm, lifetime, &passphrase, protocol_version)
            .map_err(|e| di_error(&e))?;
    Ok(TokenFactoryObject::value(
        LCOBUCCI_FACTORY,
        Arc::new(factory),
    ))
}

/// `new DefaultClaimsTokenFactory($decorated, $defaultClaims)`.
fn new_default_claims_token_factory(arguments: &PhpArray) -> DiResult<Value> {
    let arguments = Arguments::new(DEFAULT_CLAIMS_TOKEN_FACTORY, "__construct", arguments);
    let decorated = arguments
        .token_factory(0, "decorated", false)?
        .ok_or_else(|| arguments.error(0, "decorated", TOKEN_FACTORY_INTERFACE, &Value::Null))?;
    let claims = arguments.array(1, "defaultClaims")?;
    Ok(TokenFactoryObject::value(
        DEFAULT_CLAIMS_TOKEN_FACTORY,
        Arc::new(DefaultClaimsTokenFactory::new(decorated, claims)),
    ))
}

/// `WebTokenFactory::fromJwksUri($jwksUri, $httpClient, $algorithm,
/// $keyId, $jwtLifetime)`.
fn web_token_factory_from_jwks_uri(arguments: &PhpArray) -> DiResult<Value> {
    let arguments = Arguments::new(WEB_TOKEN_FACTORY, "fromJwksUri", arguments);
    let jwks_uri = arguments.string(0, "jwksUri", None)?;
    let http_client = http_client_of(&arguments, 1, "httpClient")?;
    let algorithm = arguments.string(2, "algorithm", Some("HS256"))?;
    let key_id = arguments.optional_string(3, "keyId")?;
    let lifetime = arguments.optional_int(4, "jwtLifetime", Some(0))?;
    let factory = WebTokenFactory::from_jwks_uri(
        &jwks_uri,
        http_client,
        &algorithm,
        key_id.as_deref(),
        lifetime,
    )
    .map_err(|e| di_error(&e))?;
    Ok(TokenFactoryObject::value(
        WEB_TOKEN_FACTORY,
        Arc::new(factory),
    ))
}

/// A `?HttpClientInterface` argument.
fn http_client_of(
    arguments: &Arguments<'_>,
    index: usize,
    name: &str,
) -> DiResult<Option<SharedHttpClient>> {
    match arguments.get(index) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => HttpClientObject::of(value)
            .map(|client| Some(Arc::new(client) as SharedHttpClient))
            .ok_or_else(|| {
                arguments.error(
                    index,
                    name,
                    "?Symfony\\Contracts\\HttpClient\\HttpClientInterface",
                    value,
                )
            }),
    }
}

/// `new Grant($actions, $topics, $payload)`.
fn new_grant(arguments: &PhpArray) -> DiResult<Value> {
    let arguments = Arguments::new(GRANT, "__construct", arguments);
    let actions: Vec<String> = arguments
        .array(0, "actions")?
        .values()
        .map(|action| {
            action
                .to_php_string()
                .map_or_else(String::new, |s| s.to_string_lossy().into_owned())
        })
        .collect();
    let topics = arguments.array(1, "topics")?;
    let payload = arguments.get(2).cloned().unwrap_or_default();
    Ok(GrantObject::value(Grant::new(&actions, topics, payload)))
}

/// `new HubRegistry($defaultHub, $hubs)`.
fn new_hub_registry(arguments: &PhpArray) -> DiResult<Value> {
    let arguments = Arguments::new(HUB_REGISTRY, "__construct", arguments);
    let default_value = arguments.get(0).cloned().unwrap_or_default();
    let default_hub = hub_of(&default_value)
        .ok_or_else(|| arguments.error(0, "defaultHub", HUB_INTERFACE, &default_value))?;
    let mut hubs = Vec::new();
    for (key, hub) in arguments.array(1, "hubs")?.iter() {
        let name = key
            .to_value()
            .to_php_string()
            .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
        let hub = hub_of(hub).ok_or_else(|| arguments.error(1, "hubs", "array", hub))?;
        hubs.push((name, hub));
    }
    Ok(Value::Object(Arc::new(HubRegistryObject(
        HubRegistry::new(default_hub, hubs),
    ))))
}

/// `new MercureTransportFactory($registry, $dispatcher, $client)`, for the
/// service that symfony/notifier's bundle declares.
#[cfg(feature = "notifier")]
fn new_mercure_transport_factory(arguments: &PhpArray) -> DiResult<Value> {
    let dispatcher = dispatcher_argument(arguments, 1);
    let arguments = Arguments::new(MercureTransportFactory::CLASS, "__construct", arguments);
    let registry_value = arguments.get(0).cloned().unwrap_or_default();
    let registry = hub_registry_of(&registry_value)
        .ok_or_else(|| arguments.error(0, "registry", HUB_REGISTRY, &registry_value))?;
    Ok(transport_factory_value(
        MercureTransportFactory::CLASS,
        Arc::new(MercureTransportFactory::new(registry, dispatcher)),
    ))
}

/// `new TraceableHub($hub, $stopwatch)`.
fn new_traceable_hub(arguments: &PhpArray) -> DiResult<Value> {
    let arguments = Arguments::new(TRACEABLE_HUB, "__construct", arguments);
    let hub_value = arguments.get(0).cloned().unwrap_or_default();
    let hub =
        hub_of(&hub_value).ok_or_else(|| arguments.error(0, "hub", HUB_INTERFACE, &hub_value))?;
    let stopwatch_value = arguments.get(1).cloned().unwrap_or_default();
    let stopwatch = StopwatchObject::of(&stopwatch_value).ok_or_else(|| {
        arguments.error(
            1,
            "stopwatch",
            "Symfony\\Component\\Stopwatch\\Stopwatch",
            &stopwatch_value,
        )
    })?;
    Ok(HubObject::traceable_value(Arc::new(TraceableHub::new(
        hub, stopwatch,
    ))))
}

/// `HubFactory::create(...)`.
fn hub_factory_create(arguments: &PhpArray) -> DiResult<Value> {
    let arguments = Arguments::new(HUB_FACTORY, "create", arguments);
    let token_provider = match arguments.get(1) {
        None | Some(Value::Null) => None,
        Some(value) => Some(token_provider_of(value).ok_or_else(|| {
            arguments.error(
                1,
                "tokenProvider",
                &format!("?{TOKEN_PROVIDER_INTERFACE}"),
                value,
            )
        })?),
    };
    let hub = hub_factory::create(HubArguments {
        url: arguments.optional_string(0, "url")?,
        token_provider,
        token_factory: arguments.token_factory(2, "tokenFactory", true)?,
        public_url: arguments.optional_string(3, "publicUrl")?,
        http_client: http_client_of(&arguments, 4, "httpClient")?,
        cookie_name: arguments.optional_string(5, "cookieName")?,
        protocol_version: Some(arguments.protocol_version(6, "protocolVersion", None)?),
    })
    .map_err(|e| di_error(&e))?;
    let class = if (hub.as_ref() as &dyn Any).is::<Hub>() {
        HUB
    } else {
        FRANKEN_PHP_HUB
    };
    Ok(HubObject::value(class, hub))
}

/// `HubFactory::createPublisherTokenProvider($factory, $grants,
/// $audience)`.
fn hub_factory_create_publisher_token_provider(arguments: &PhpArray) -> DiResult<Value> {
    let arguments = Arguments::new(HUB_FACTORY, "createPublisherTokenProvider", arguments);
    let factory = arguments
        .token_factory(0, "factory", false)?
        .ok_or_else(|| arguments.error(0, "factory", TOKEN_FACTORY_INTERFACE, &Value::Null))?;
    let grants = arguments.grants(1, "grants")?;
    let audience: Vec<Option<String>> = arguments
        .array(2, "audience")?
        .values()
        .map(|url| {
            url.to_php_string()
                .map(|s| s.to_string_lossy().into_owned())
        })
        .collect();
    let provider = hub_factory::create_publisher_token_provider(factory, grants, &audience);
    Ok(TokenProviderObject::value(
        FACTORY_TOKEN_PROVIDER,
        Arc::new(provider),
    ))
}

/// A class constructor or static factory.
type Constructor = fn(&PhpArray) -> DiResult<Value>;

/// A public static method of `parameters` run by `f`.
fn static_method(name: &str, parameters: &[&str], f: Constructor) -> MethodMetadata {
    MethodMetadata::public(name)
        .with_static(true)
        .with_parameters(
            parameters
                .iter()
                .map(|p| ParameterMetadata::new(p, None))
                .collect(),
        )
        .with_implementation(f)
}

/// Classes whose services are not created here (yet): the container
/// still reflects them (`ResolveClassPass` checks that a class-named
/// service ID is a class).
fn register_reflected_classes(registry: &mut ClassRegistry) {
    let classes: [(&str, &[&str]); 2] = [
        (HUB, &[REMOTE_HUB_INTERFACE, HUB_INTERFACE]),
        (FRANKEN_PHP_HUB, &[HUB_INTERFACE]),
    ];
    for (class, interfaces) in classes {
        registry.add_class(ClassMetadata::class(class).with_interfaces(interfaces));
    }
    let interfaces = iter::once(&EVENT_SUBSCRIBER_INTERFACE).chain(COLLECTOR);
    for interface in interfaces {
        if registry.class(interface).is_none() {
            registry.add_class(ClassMetadata::interface(interface));
        }
    }
}

/// The interfaces of the component's tokens and hubs.
fn register_interfaces(registry: &mut ClassRegistry) {
    let create = MethodMetadata::public("create").with_parameters(vec![
        ParameterMetadata::new("grants", Some("array")).with_default(Value::Array(PhpArray::new())),
        ParameterMetadata::new("additionalClaims", Some("array"))
            .with_default(Value::Array(PhpArray::new())),
    ]);
    registry.add_class(ClassMetadata::interface(TOKEN_FACTORY_INTERFACE).with_method(create));
    registry.add_class(
        ClassMetadata::interface(TOKEN_PROVIDER_INTERFACE)
            .with_method(MethodMetadata::public("getJwt")),
    );
    registry.add_class(ClassMetadata::interface(HUB_INTERFACE));
    registry.add_class(
        ClassMetadata::interface(REMOTE_HUB_INTERFACE).with_interfaces(&[HUB_INTERFACE]),
    );
}

/// The transport factory of symfony/mercure-notifier.
#[cfg(feature = "notifier")]
fn register_notifier_class(registry: &mut ClassRegistry) {
    registry.add_class(
        ClassMetadata::class(MercureTransportFactory::CLASS)
            .with_interfaces(&[TRANSPORT_FACTORY_INTERFACE])
            .with_constructor(new_mercure_transport_factory),
    );
}

/// Declares to `registry` the constructors of the bundle's services and
/// the interfaces their definitions name.
pub fn register_classes(registry: &mut ClassRegistry) {
    register_interfaces(registry);

    let constructors: [(&str, &[&str], Constructor); 14] = [
        (AUTHORIZATION, &[], new_authorization),
        (DISCOVERY, &[], new_discovery),
        (UPDATE_HANDLER, &[], new_update_handler),
        (
            MERCURE_DATA_COLLECTOR,
            COLLECTOR,
            new_mercure_data_collector,
        ),
        (
            SET_COOKIE_SUBSCRIBER,
            &[EVENT_SUBSCRIBER_INTERFACE],
            new_set_cookie_subscriber,
        ),
        (TWIG_MERCURE_EXTENSION, &[], new_twig_mercure_extension),
        (
            STATIC_TOKEN_PROVIDER,
            &[TOKEN_PROVIDER_INTERFACE],
            new_static_token_provider,
        ),
        (
            CALLABLE_TOKEN_PROVIDER,
            &[TOKEN_PROVIDER_INTERFACE],
            new_callable_token_provider,
        ),
        (
            FACTORY_TOKEN_PROVIDER,
            &[TOKEN_PROVIDER_INTERFACE],
            new_factory_token_provider,
        ),
        (
            LCOBUCCI_FACTORY,
            &[TOKEN_FACTORY_INTERFACE],
            new_lcobucci_factory,
        ),
        (
            DEFAULT_CLAIMS_TOKEN_FACTORY,
            &[TOKEN_FACTORY_INTERFACE],
            new_default_claims_token_factory,
        ),
        (GRANT, &[], new_grant),
        (HUB_REGISTRY, &[], new_hub_registry),
        (
            TRACEABLE_HUB,
            &[HUB_INTERFACE, RESET_INTERFACE],
            new_traceable_hub,
        ),
    ];
    for (class, interfaces, constructor) in constructors {
        registry.add_class(
            ClassMetadata::class(class)
                .with_interfaces(interfaces)
                .with_constructor(constructor),
        );
    }

    #[cfg(feature = "notifier")]
    register_notifier_class(registry);

    #[cfg(feature = "security-http")]
    registry.add_class(
        ClassMetadata::class(CLEAR_COOKIE_LISTENER)
            .with_constructor(new_clear_subscriber_cookie_on_logout_listener),
    );

    register_reflected_classes(registry);
    register_collector_class(
        MERCURE_DATA_COLLECTOR,
        Arc::new(|data| Box::new(MercureDataCollector::from_serialized(data))),
    );

    registry.add_class(
        ClassMetadata::class(WEB_TOKEN_FACTORY)
            .with_interfaces(&[TOKEN_FACTORY_INTERFACE])
            .with_method(static_method(
                "fromJwksUri",
                &["jwksUri", "httpClient", "algorithm", "keyId", "jwtLifetime"],
                web_token_factory_from_jwks_uri,
            )),
    );
    registry.add_class(
        ClassMetadata::class(HUB_FACTORY)
            .with_method(static_method(
                "create",
                &[
                    "url",
                    "tokenProvider",
                    "tokenFactory",
                    "publicUrl",
                    "httpClient",
                    "cookieName",
                    "protocolVersion",
                ],
                hub_factory_create,
            ))
            .with_method(static_method(
                "createPublisherTokenProvider",
                &["factory", "grants", "audience"],
                hub_factory_create_publisher_token_provider,
            )),
    );
}

#[cfg(test)]
mod tests {
    use mercure::franken_php_hub::FrankenPhpHub;

    use super::*;

    #[test]
    fn grant_round_trips_through_its_object() {
        let grant = Grant::with_topics(&["publish"], &["*"]);
        assert_eq!(grant_of(&GrantObject::value(grant.clone())), Some(grant));
    }

    #[test]
    fn a_hub_object_is_a_hub_interface() {
        let hub = Arc::new(FrankenPhpHub::new(
            "https://example.com/.well-known/mercure",
            None,
            None,
            ProtocolVersion::V1,
        ));
        let value = HubObject::value(FRANKEN_PHP_HUB, hub);
        let object = value.as_object().map(|o| o.instance_of(HUB_INTERFACE));
        assert_eq!(object, Some(true));
    }
}
