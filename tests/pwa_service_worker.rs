use laravel::Application;
use laravel::config::Env;
use laravel::testing::MakesHttpRequests;
use laravel_rust_pwa_service_worker::{
    PwaServiceWorker, PwaServiceWorkerConfig, PwaServiceWorkerServiceProvider,
};

#[test]
fn renders_config_as_js_values() {
    let worker = PwaServiceWorker::new(PwaServiceWorkerConfig {
        build_manifest: "missing/manifest.json".into(),
        cache_prefix: "shop".into(),
        precache_urls: vec!["/offline".into(), "/</script>".into()],
        ..PwaServiceWorkerConfig::default()
    });
    let js = worker.render();
    assert!(js.contains("const VERSION = \"dev\";"));
    assert!(js.contains("const CACHE_PREFIX = \"shop\";"));
    assert!(js.contains("const PRECACHE_URLS = [\"/offline\",\"/\\u003c/script>\"];"));
    assert!(js.contains(r#"const PASSTHROUGH_EXACT = ["/sw.js","/manifest.json"];"#));
    assert!(!js.contains("__"), "every token replaced");
}

#[test]
fn version_tracks_the_build_manifest() {
    let dir = std::env::temp_dir().join(format!("pwa-sw-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let manifest = dir.join("manifest.json");
    let worker = PwaServiceWorker::new(PwaServiceWorkerConfig {
        build_manifest: manifest.clone(),
        ..PwaServiceWorkerConfig::default()
    });

    std::fs::write(&manifest, r#"{"app.js":"app-1.js"}"#).unwrap();
    let first = worker.version();
    std::fs::write(&manifest, r#"{"app.js":"app-2.js"}"#).unwrap();
    let second = worker.version();
    std::fs::remove_dir_all(&dir).unwrap();

    assert_eq!(first.len(), 12);
    assert_ne!(first, second, "a rebuild changes the version");
}

fn app(env: &[(&str, &str)]) -> Application {
    let mut vars = Env::default();
    vars.set(
        env.iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
    );
    Application::configure()
        .replace_env(vars)
        .with_providers(|providers| {
            providers.add(PwaServiceWorkerServiceProvider);
        })
        .create()
}

#[tokio::test]
async fn serves_the_worker_with_its_headers() {
    let app = app(&[("PWA_SW_CACHE_PREFIX", "acme")]);
    let response = app.get("/sw.js").await;
    response
        .assert_ok()
        .assert_header("content-type", "application/javascript; charset=utf-8")
        .assert_header("service-worker-allowed", "/")
        .assert_header("cache-control", "no-cache, max-age=0, must-revalidate");
    assert!(response.text().contains("const CACHE_PREFIX = \"acme\";"));
}

#[tokio::test]
async fn path_and_switch_come_from_env() {
    app(&[("PWA_SW_PATH", "/service-worker.js")])
        .get("/service-worker.js")
        .await
        .assert_ok();
    app(&[("PWA_SW_ENABLED", "false")])
        .get("/sw.js")
        .await
        .assert_status(404);
}
