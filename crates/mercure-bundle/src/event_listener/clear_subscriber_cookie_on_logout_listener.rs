//! Clears the subscriber authorization cookie of every hub on logout, so
//! that the browser can't keep subscribing to the private topics of the
//! user who logged out until the cookie or its token expires.
//!
//! Upstream: symfony/mercure-bundle src/EventListener/ClearSubscriberCookieOnLogoutListener.php

use std::fmt;

use mercure::authorization::Authorization;
use mercure::hub_registry::HubRegistry;
use mercure::{Error, Result as MercureResult};
use php2rs_compatibility_tools::value::{PhpArray, Value};
use symfony_event_dispatcher::{
    Callable, EventDispatcherInterface, EventObject, Throwable, UndefinedMethod,
};
use symfony_http_foundation::cookie_object::CookieObject;
use symfony_http_kernel::event::ResponseEvent;
use symfony_security_http::event::LogoutEvent;

/// `ClearSubscriberCookieOnLogoutListener::class`.
pub const CLASS: &str =
    "Symfony\\Bundle\\MercureBundle\\EventListener\\ClearSubscriberCookieOnLogoutListener";

/// `ClearSubscriberCookieOnLogoutListener::ATTRIBUTE`.
const ATTRIBUTE: &str = "_mercure_logout_cookies";

/// `Symfony\Component\Mercure\Exception\ExceptionInterface`.
const EXCEPTION_INTERFACE: &str = "Symfony\\Component\\Mercure\\Exception\\ExceptionInterface";

/// A `\Closure(): T` that builds a service at its first call.
pub type ServiceClosure<T> = Box<dyn Fn() -> MercureResult<T> + Send + Sync>;

/// `final class ClearSubscriberCookieOnLogoutListener`.
pub struct ClearSubscriberCookieOnLogoutListener {
    hubs: ServiceClosure<HubRegistry>,
    authorization: ServiceClosure<Authorization>,
}

impl fmt::Debug for ClearSubscriberCookieOnLogoutListener {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClearSubscriberCookieOnLogoutListener")
            .finish_non_exhaustive()
    }
}

impl ClearSubscriberCookieOnLogoutListener {
    /// `new ClearSubscriberCookieOnLogoutListener($hubs, $authorization)`.
    #[must_use]
    pub fn new(
        hubs: ServiceClosure<HubRegistry>,
        authorization: ServiceClosure<Authorization>,
    ) -> Self {
        Self {
            hubs,
            authorization,
        }
    }

    /// `onLogout($event)`.
    ///
    /// # Errors
    ///
    /// What the hubs or the authorization helper throw when they are
    /// built, except a `\LogicException` of the hubs.
    pub fn on_logout(&self, event: &LogoutEvent) -> MercureResult<()> {
        let hubs = match (self.hubs)() {
            Ok(hubs) => hubs,
            // a hub that can't be built (e.g. an empty "url" outside
            // FrankenPHP) can't have set a cookie either
            Err(error) if error.is_instance_of("LogicException") => return Ok(()),
            Err(error) => return Err(error),
        };

        let request = event.get_request();
        let mut cookies = Vec::new();
        for (name, hub) in hubs.all() {
            if hub.factory().is_none() {
                continue;
            }

            let cookie = (self.authorization)().and_then(|authorization| {
                request.with_mut(|request| authorization.create_clear_cookie(request, Some(name)))
            });
            match cookie {
                Ok(cookie) => cookies.push(CookieObject::value(cookie)),
                // a hub on another second-level domain or with a reserved
                // cookie name prefix its URL doesn't satisfy
                Err(error)
                    if error.is_instance_of(EXCEPTION_INTERFACE)
                        || error.is_instance_of("InvalidArgumentException") => {}
                Err(error) => return Err(error),
            }
        }

        request.with_mut(|request| {
            request
                .attributes_mut()
                .set(ATTRIBUTE, Value::Array(PhpArray::list(cookies)));
        });
        Ok(())
    }

    /// `onKernelResponse($event)`.
    #[expect(clippy::unused_self, reason = "upstream's instance method")]
    pub fn on_kernel_response(&self, event: &ResponseEvent) {
        let cookies = event.get_request().with_mut(|request| {
            let cookies = request.attributes().get(ATTRIBUTE, Value::Null);
            if !cookies.is_null() {
                request.attributes_mut().remove(ATTRIBUTE);
            }
            cookies
        });
        let Value::Array(cookies) = cookies else {
            return;
        };
        event.get_response().with_mut(|response| {
            for cookie in cookies.values().filter_map(CookieObject::cookie) {
                response.headers_mut().set_cookie(cookie);
            }
        });
    }
}

/// `$event` as the event the method takes, or PHP's `TypeError`.
fn event_as<'a, T: EventObject>(
    event: &'a dyn EventObject,
    method: &str,
    class: &str,
) -> Result<&'a T, Throwable> {
    event.downcast_ref::<T>().ok_or_else(|| {
        Box::new(Error::with_class(
            "TypeError",
            Vec::new(),
            format!(
                "{CLASS}::{method}(): Argument #1 ($event) must be of type {class}, {} given",
                event.class()
            ),
            None,
        )) as Throwable
    })
}

impl Callable for ClearSubscriberCookieOnLogoutListener {
    fn class(&self) -> &'static str {
        CLASS
    }

    fn call(
        &self,
        method: &str,
        event: &mut dyn EventObject,
        _event_name: &str,
        _dispatcher: &dyn EventDispatcherInterface,
    ) -> Result<(), Throwable> {
        match method {
            "onLogout" => self
                .on_logout(event_as(event, method, LogoutEvent::CLASS)?)
                .map_err(|e| Box::new(e) as Throwable),
            "onKernelResponse" => {
                self.on_kernel_response(event_as(event, method, ResponseEvent::CLASS)?);
                Ok(())
            }
            other => Err(UndefinedMethod::error(CLASS, other)),
        }
    }
}
