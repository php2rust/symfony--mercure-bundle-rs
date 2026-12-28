//! Port of tests/EventListener/ClearSubscriberCookieOnLogoutListenerTest.php,
//! and the listener as a service of the container.
//!
//! Upstream: symfony/mercure-bundle tests/EventListener/ClearSubscriberCookieOnLogoutListenerTest.php

#![expect(
    clippy::disallowed_types,
    reason = "hubs, token factories and the kernel are shared services (Arc)"
)]

use std::sync::Arc;

use mercure::authorization::Authorization;
use mercure::hub::{Hub, HubOptions};
use mercure::hub_interface::SharedHub;
use mercure::hub_registry::HubRegistry;
use mercure::jwt::static_token_provider::StaticTokenProvider;
use mercure::jwt::token_factory_interface::{SharedTokenFactory, TokenFactoryInterface};
use mercure::{Error, Grant, ProtocolVersion};
use mercure_bundle::event_listener::clear_subscriber_cookie_on_logout_listener::{
    CLASS, ClearSubscriberCookieOnLogoutListener,
};
use php2rs_compatibility_tools::value::{Handle, PhpArray, Value, php_array};
use symfony_dependency_injection::InvalidBehavior;
use symfony_dependency_injection::loader::{lock, shared};
use symfony_event_dispatcher::dependency_injection::callable_of;
use symfony_event_dispatcher::{EventDispatcher, EventObject};
use symfony_http_foundation::cookie::Cookie;
use symfony_http_foundation::header_bag::{Cookies, ResponseHeaderBag};
use symfony_http_foundation::request::Request;
use symfony_http_foundation::request_stack::RequestHandle;
use symfony_http_foundation::response::Response;
use symfony_http_kernel::controller::ResponseHandle;
use symfony_http_kernel::event::ResponseEvent;
use symfony_http_kernel::exception::Throwable;
use symfony_http_kernel::http_kernel::HttpKernelInterface;
use symfony_security_http::event::LogoutEvent;

use crate::support;

/// `$this->createMock(HttpKernelInterface::class)`.
struct StubKernel;

impl HttpKernelInterface for StubKernel {
    fn handle(&self, _: &RequestHandle, _: i64, _: bool) -> Result<ResponseHandle, Throwable> {
        Ok(Handle::new(Response::default()))
    }
}

/// The anonymous token factory.
#[derive(Debug)]
struct TokenFactory;

impl TokenFactoryInterface for TokenFactory {
    fn create(&self, _: &[Grant], _: &PhpArray) -> mercure::Result<String> {
        Ok("token".to_owned())
    }
}

/// `createHub($publicUrl, $cookieName, $factory)`.
fn create_hub(public_url: &str, cookie_name: Option<&str>, factory: bool) -> SharedHub {
    Arc::new(
        Hub::new(
            public_url.to_owned(),
            Arc::new(StaticTokenProvider::new("token")),
            HubOptions {
                jwt_factory: factory.then(|| Arc::new(TokenFactory) as SharedTokenFactory),
                public_url: Some(public_url.to_owned()),
                http_client: None,
                cookie_name: cookie_name.map(str::to_owned),
                protocol_version: Some(ProtocolVersion::V1),
            },
        )
        .unwrap(),
    )
}

/// `new HubRegistry(reset($hubs), $hubs)`.
fn registry(hubs: &[(&str, SharedHub)]) -> HubRegistry {
    HubRegistry::new(
        Arc::clone(&hubs[0].1),
        hubs.iter()
            .map(|(name, hub)| ((*name).to_owned(), Arc::clone(hub)))
            .collect(),
    )
}

/// `Request::create($uri)`.
fn create_request(uri: &str) -> RequestHandle {
    Handle::new(Request::create(uri).unwrap())
}

/// `createResponseEvent($request, $response)`.
fn create_response_event(request: &RequestHandle, response: Response) -> ResponseEvent {
    ResponseEvent::new(
        Arc::new(StubKernel),
        request.clone(),
        1, // HttpKernelInterface::MAIN_REQUEST
        Handle::new(response),
        None,
    )
}

/// `logout($hubs, $uri, $response)`: the cookies of the response.
fn logout(hubs: &[(&str, SharedHub)], uri: &str, response: Response) -> Vec<Cookie> {
    let registry = registry(hubs);
    let authorization = Authorization::new(registry.clone());
    let listener = ClearSubscriberCookieOnLogoutListener::new(
        Box::new(move || Ok(registry.clone())),
        Box::new(move || Ok(authorization.clone())),
    );

    let request = create_request(uri);
    listener
        .on_logout(&LogoutEvent::new(request.clone(), None))
        .unwrap();
    let event = create_response_event(&request, response);
    listener.on_kernel_response(&event);

    cookies(&event)
}

/// `$event->getResponse()->headers->getCookies()`.
fn cookies(event: &ResponseEvent) -> Vec<Cookie> {
    let cookies = event
        .get_response()
        .with(|response| {
            response
                .headers()
                .get_cookies(ResponseHeaderBag::COOKIES_FLAT)
        })
        .unwrap();
    let Cookies::Flat(cookies) = cookies else {
        panic!("not flat");
    };
    cookies
}

/// `cookieNames($response)`.
fn cookie_names(cookies: &[Cookie]) -> Vec<String> {
    cookies.iter().map(|c| c.name().to_string()).collect()
}

/// The logout page of upstream's `logout()`.
const LOGOUT: &str = "https://example.com/logout";

#[test]
fn testClearsTheCookieOfEveryHub() {
    let cookies = logout(
        &[
            (
                "default",
                create_hub("https://example.com/.well-known/mercure", None, true),
            ),
            (
                "other",
                create_hub(
                    "https://hub.example.com/.well-known/mercure",
                    Some("other_access_token"),
                    true,
                ),
            ),
        ],
        LOGOUT,
        Response::default(),
    );

    let [default, other] = cookies.as_slice() else {
        panic!("{} cookies", cookies.len());
    };
    assert_eq!(default.name().to_string(), "__Secure-mercure_access_token");
    assert_eq!(default.path().to_string(), "/.well-known/mercure");
    assert!(default.domain().is_none());
    assert!(default.is_cleared());

    assert_eq!(other.name().to_string(), "other_access_token");
    assert_eq!(
        other.domain().map(ToString::to_string).as_deref(),
        Some("example.com")
    );
    assert!(other.is_cleared());
}

#[test]
fn testOverridesACookieSetDuringTheLogoutRequest() {
    let hubs = [(
        "default",
        create_hub("https://example.com/.well-known/mercure", None, true),
    )];
    let authorization = Authorization::new(registry(&hubs));

    let mut response = Response::default();
    let cookie = authorization
        .create_cookie(
            &mut Request::create("https://example.com/").unwrap(),
            &Value::Array(PhpArray::list([Value::from("https://example.com/private")])),
            None,
            PhpArray::new(),
            None,
        )
        .unwrap();
    response.headers_mut().set_cookie(cookie);

    let cookies = logout(&hubs, LOGOUT, response);

    assert_eq!(cookies.len(), 1);
    assert!(cookies[0].is_cleared());
}

#[test]
fn testSkipsAHubWithoutTokenFactory() {
    let cookies = logout(
        &[(
            "default",
            create_hub("https://example.com/.well-known/mercure", None, false),
        )],
        LOGOUT,
        Response::default(),
    );

    assert_eq!(cookies, Vec::<Cookie>::new());
}

#[test]
fn testSkipsAHubOnAnotherSecondLevelDomain() {
    let cookies = logout(
        &[
            (
                "default",
                create_hub("https://example.com/.well-known/mercure", None, true),
            ),
            (
                "remote",
                create_hub(
                    "https://mercure.example.org/.well-known/mercure",
                    Some("remote_access_token"),
                    true,
                ),
            ),
        ],
        LOGOUT,
        Response::default(),
    );

    assert_eq!(cookie_names(&cookies), ["__Secure-mercure_access_token"]);
}

#[test]
fn testSkipsASecureCookieOverPlainHttp() {
    let cookies = logout(
        &[(
            "default",
            create_hub("http://example.com/.well-known/mercure", None, true),
        )],
        "http://example.com/logout",
        Response::default(),
    );

    assert_eq!(cookies, Vec::<Cookie>::new());
}

#[test]
fn testSkipsAHostPrefixedCookieOutsideTheRootPath() {
    let cookies = logout(
        &[
            (
                "default",
                create_hub("https://example.com/.well-known/mercure", None, true),
            ),
            (
                "host",
                create_hub(
                    "https://example.com/.well-known/mercure",
                    Some("__Host-mercure_access_token"),
                    true,
                ),
            ),
        ],
        LOGOUT,
        Response::default(),
    );

    assert_eq!(cookie_names(&cookies), ["__Secure-mercure_access_token"]);
}

#[test]
fn testDoesNothingWhenTheHubsCannotBeBuilt() {
    let listener = ClearSubscriberCookieOnLogoutListener::new(
        Box::new(|| Err(Error::logic("No \"url\" is configured for this hub."))),
        Box::new(|| Err(Error::logic("No \"url\" is configured for this hub."))),
    );

    let request = create_request(LOGOUT);
    listener
        .on_logout(&LogoutEvent::new(request.clone(), None))
        .unwrap();
    let event = create_response_event(&request, Response::default());
    listener.on_kernel_response(&event);

    assert_eq!(cookies(&event), Vec::<Cookie>::new());
}

#[test]
fn testDoesNothingWithoutLogout() {
    let registry = registry(&[(
        "default",
        create_hub("https://example.com/.well-known/mercure", None, true),
    )]);
    let authorization = Authorization::new(registry.clone());
    let listener = ClearSubscriberCookieOnLogoutListener::new(
        Box::new(move || Ok(registry.clone())),
        Box::new(move || Ok(authorization.clone())),
    );

    let event = create_response_event(&create_request("https://example.com/"), Response::default());
    listener.on_kernel_response(&event);

    assert_eq!(cookies(&event), Vec::<Cookie>::new());
}

/// Logs out through the listener that the container of `hub` builds.
fn logout_with_container(hub: PhpArray) -> Vec<Cookie> {
    let mut container = support::load(php_array!["hubs" => php_array!["default" => hub]], false);
    container.get_definition(CLASS).unwrap().set_public(true);
    container.compile(false).unwrap();
    let container = shared(container);
    lock(&container).set_shared(Arc::downgrade(&container));
    let listener = lock(&container)
        .get(CLASS, InvalidBehavior::Exception)
        .unwrap()
        .unwrap();
    let listener = callable_of(&listener).unwrap();
    let call = |method: &str, event: &mut dyn EventObject| {
        listener
            .call(method, event, "", &EventDispatcher::new())
            .unwrap();
    };

    let request = create_request(LOGOUT);
    call("onLogout", &mut LogoutEvent::new(request.clone(), None));
    let mut event = create_response_event(&request, Response::default());
    call("onKernelResponse", &mut event);
    cookies(&event)
}

#[test]
fn the_container_builds_the_listener() {
    let cookies = logout_with_container(php_array![
        "url" => "https://example.com/.well-known/mercure",
        "jwt" => php_array!["secret" => "!ChangeMe!ChangeMe!ChangeMe!ChangeMe!"],
        "protocol_version" => "0.x",
    ]);

    assert_eq!(cookie_names(&cookies), ["mercureAuthorization"]);
    assert!(cookies[0].is_cleared());
}

/// Neither "url" nor "`public_url`": `HubFactory` throws a
/// `\LogicException`, which the listener ignores.
#[test]
fn a_hub_the_container_cannot_build_sets_no_cookie() {
    let cookies = logout_with_container(php_array!["cookie_name" => "cookie"]);

    assert_eq!(cookies, Vec::<Cookie>::new());
}
