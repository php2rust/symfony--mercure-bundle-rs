<a href="https://php2rust.io"><img src="https://raw.githubusercontent.com/php2rust/.github/main/php2rust.svg" alt="php2rust — PHP to Rust" width="360" height="88"></a>

[Website](https://php2rust.io) · [All projects](https://github.com/php2rust)

_php2rust is an independent project. It is not affiliated with, or endorsed by, the authors of the original PHP software._

# php2rs-rustfony-mercure-bundle

The crate `php2rs-rustfony-mercure-bundle` (library name `mercure_bundle`): a port of
[symfony/mercure-bundle](https://github.com/symfony/mercure-bundle) 0.7.0
(`04336923`), the bundle that configures [Mercure](https://mercure.rocks)
hubs in a Symfony application. It runs on php2rust's Symfony
(php2rust/symfony--symfony-rs) and php2rust/symfony--mercure-rs.
This port is MIT; the upstream notice (MIT, Kévin Dunglas) is in
`LICENSE-UPSTREAM`. Unofficial, not affiliated with or endorsed by the
Symfony project, Kévin Dunglas or Les-Tilleuls.coop.

Each PHP file ported adds a row here; nothing outside this table is
claimed. The per-test status is in `parity/symfony/mercure-bundle.tsv`
(65 of 65 ported).

| Contract | Source | Evidence |
|---|---|---|
| The `mercure` configuration tree: hubs, `jwt` (value, provider, factory, secret, `jwks_uri`, algorithm, publish, subscribe, passphrase, lifetime), split publisher and subscriber tokens, `protocol_version`, the validation messages | `src/DependencyInjection/Configuration.php` | ConfigurationTest (all) |
| `HubFactory::create()` and `createPublisherTokenProvider()` | `src/HubFactory.php` | HubFactoryTest (all) |
| `MercureExtension::load()`: hubs, token providers and factories, hub aliases and named autowiring aliases, `HubRegistry`, `Authorization`, `Discovery`, `SetCookieSubscriber`, the Twig extension, the traceable hubs and data collector in debug, the logout listener (`clear_cookie_on_logout`), the Turbo broadcaster services | `src/DependencyInjection/MercureExtension.php` | MercureExtensionTest (all) |
| `ClearSubscriberCookieOnLogoutListener`: clears the subscriber cookie of every hub on `LogoutEvent` | `src/EventListener/ClearSubscriberCookieOnLogoutListener.php` | ClearSubscriberCookieOnLogoutListenerTest (all) |
| `MercureBundle::build()`: `StimulusHelperPass` and the `Authorization` cookie lifetime from `session.storage.options` | `src/MercureBundle.php`, `src/DependencyInjection/CompilerPass/StimulusHelperPass.php` | MercureBundleTest (all) |
| `MercureDataCollector` (collect, reset, counts, duration, memory) | `src/DataCollector/MercureDataCollector.php` | No upstream tests |
| The profiler template and icon | `src/Resources/views/` | Copied |

The container creates the services through `service_objects`: PHP-object
wrappers for hubs, the registry, `Authorization`, `Discovery`, the
message handler, the data collector, token providers and factories, and
grants, and the constructors and static factories the definitions name.

Differences from PHP:

- PHP's `class_exists()` checks: the bundle's dependencies (symfony/mercure,
  Stopwatch, Twig, lcobucci/jwt and web-token/jwt-library) are always
  present. ux-turbo's `Broadcaster` is looked up in the container's class
  registry; `MercureExtension::new(Some(false))` acts as if web-token is
  not installed.
- `class_exists(LogoutEvent::class)` is the crate feature `security-http`,
  which is on by default: without it, the logout listener is not
  registered.
- The crate feature `notifier` declares the constructor of
  `MercureTransportFactory` (symfony/mercure-notifier), which the bundle of
  symfony/notifier puts in the container.
- The services of ux-turbo (`TurboStreamListenRenderer`, `Broadcaster`)
  have no constructor here: they are classes of ux-turbo, whose port
  declares them.
