//! Service worker for Laravel for Rust PWAs, served at `/sw.js`.
//!
//! The cache version tracks the Vite build manifest hash, so every asset rebuild busts the cache
//! without editing the worker. Navigations are network-first with an offline fallback, hashed
//! build assets cache-first, everything else stale-while-revalidate.

use std::path::PathBuf;

use laravel::config::{Config, Env};
use laravel::container::{Inject, Registrar};
use laravel::foundation::ServiceProvider;
use laravel::http::{IntoResponse, Response};
use serde_json::json;
use sha2::{Digest, Sha256};

/// The worker template. `__NAME__` tokens are replaced with JSON values.
pub const TEMPLATE: &str = include_str!("../resources/sw.js");

/// Package config. `PWA_SW_*` env vars set the common fields; override the rest in `with_config`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PwaServiceWorkerConfig {
    /// `PWA_SW_ENABLED`, default true. When false no route is registered.
    pub enabled: bool,
    /// Route path. `PWA_SW_PATH`, default `sw.js` (keep it at the root so the scope is `/`).
    pub path: String,
    /// Vite build manifest; its hash seeds the cache version (`dev` when missing).
    pub build_manifest: PathBuf,
    /// Cache Storage name is `{cache_prefix}-v{version}`. `PWA_SW_CACHE_PREFIX`, default `pwa`.
    pub cache_prefix: String,
    /// Served for a failed navigation with nothing cached. `PWA_SW_OFFLINE_URL`, default
    /// `/offline`. Register that route yourself.
    pub offline_url: String,
    /// Seeded into the cache on install.
    pub precache_urls: Vec<String>,
    /// Path prefixes that always hit the network.
    pub passthrough_prefixes: Vec<String>,
    /// Exact paths that always hit the network.
    pub passthrough_exact: Vec<String>,
    /// Prefix of content-hashed build assets (cache-first). Empty = off.
    pub asset_prefix: String,
    /// Replaces [`TEMPLATE`] to customise the strategies (same `__NAME__` tokens).
    pub template: Option<String>,
}

impl Default for PwaServiceWorkerConfig {
    fn default() -> Self {
        let strings = |items: &[&str]| items.iter().map(|&item| item.to_owned()).collect();
        Self {
            enabled: true,
            path: "sw.js".into(),
            build_manifest: PathBuf::from("public/build/manifest.json"),
            cache_prefix: "pwa".into(),
            offline_url: "/offline".into(),
            precache_urls: strings(&["/offline", "/"]),
            passthrough_prefixes: strings(&[
                "/admin",
                "/livewire",
                "/api",
                "/horizon",
                "/telescope",
                "/pulse",
            ]),
            passthrough_exact: strings(&["/sw.js", "/manifest.json"]),
            asset_prefix: "/build/".into(),
            template: None,
        }
    }
}

/// Renders the worker.
#[derive(Debug, Clone, Default)]
pub struct PwaServiceWorker {
    config: PwaServiceWorkerConfig,
}

impl PwaServiceWorker {
    #[must_use]
    pub fn new(config: PwaServiceWorkerConfig) -> Self {
        Self { config }
    }

    /// First 12 hex chars of the build manifest's SHA-256, or `dev` when it's missing.
    #[must_use]
    pub fn version(&self) -> String {
        // ponytail: hashed on every request (tiny file); cache it if /sw.js gets hot.
        std::fs::read(&self.config.build_manifest).map_or_else(
            |_| "dev".to_owned(),
            |bytes| hex::encode(Sha256::digest(bytes))[..12].to_owned(),
        )
    }

    /// The worker JavaScript.
    #[must_use]
    pub fn render(&self) -> String {
        let c = &self.config;
        let tokens = [
            ("__VERSION__", json!(self.version())),
            ("__CACHE_PREFIX__", json!(c.cache_prefix)),
            ("__OFFLINE_URL__", json!(c.offline_url)),
            ("__PRECACHE_URLS__", json!(c.precache_urls)),
            ("__PASSTHROUGH_PREFIXES__", json!(c.passthrough_prefixes)),
            ("__PASSTHROUGH_EXACT__", json!(c.passthrough_exact)),
            ("__ASSET_PREFIX__", json!(c.asset_prefix)),
        ];
        tokens.iter().fold(
            c.template.clone().unwrap_or_else(|| TEMPLATE.to_owned()),
            // JSON is valid JS; escaping `<` keeps a value from closing an inline <script>.
            |js, (token, value)| js.replace(token, &value.to_string().replace('<', "\\u003c")),
        )
    }
}

/// The `/sw.js` handler. Export it to mount the worker yourself (with `enabled = false`).
pub async fn service_worker(worker: Inject<PwaServiceWorker>) -> Response {
    worker.render().with_headers([
        ("content-type", "application/javascript; charset=utf-8"),
        // Lets the browser accept a registration scoped to the site root.
        ("service-worker-allowed", "/"),
        // Re-validate the worker on every navigation so updates are deterministic.
        ("cache-control", "no-cache, max-age=0, must-revalidate"),
    ])
}

/// Reads `PWA_SW_*`, registers [`PwaServiceWorker`] and the worker route.
pub struct PwaServiceWorkerServiceProvider;

impl ServiceProvider for PwaServiceWorkerServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        let defaults = PwaServiceWorkerConfig::default();
        let filled = |key: &str| env.get::<String>(key).filter(|v| !v.is_empty());
        config.set(PwaServiceWorkerConfig {
            enabled: env.get("PWA_SW_ENABLED").unwrap_or(true),
            path: filled("PWA_SW_PATH").unwrap_or(defaults.path.clone()),
            cache_prefix: filled("PWA_SW_CACHE_PREFIX").unwrap_or(defaults.cache_prefix.clone()),
            offline_url: filled("PWA_SW_OFFLINE_URL").unwrap_or(defaults.offline_url.clone()),
            ..defaults
        });
    }

    fn register(&self, app: &mut Registrar) {
        let config = app.config().section::<PwaServiceWorkerConfig>().clone();
        let path = format!("/{}", config.path.trim_start_matches('/'));
        let enabled = config.enabled;
        app.instance(PwaServiceWorker::new(config));
        if enabled {
            // No middleware group: the worker needs no session/CSRF.
            app.routing().routes(move |route| {
                route.get(&path, service_worker);
            });
        }
    }
}
