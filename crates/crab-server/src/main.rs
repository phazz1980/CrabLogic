//! Binary entrypoint for `crablogic-server`.

use std::sync::Arc;
use std::time::Duration;

use crab_server::{build_router, ServerConfig};

#[tokio::main]
async fn main() {
    let config = ServerConfig::from_env();
    eprintln!(
        "CrabLogic demo server v{} binding on http://{}",
        env!("CARGO_PKG_VERSION"),
        config.bind
    );
    eprintln!(
        "  docs: {}  ui: {}  library: {}  examples: {}",
        config.docs_dir.display(),
        config.ui_dir.display(),
        config.library_dir.display(),
        config.examples_dir.display()
    );
    eprintln!(
        "  limits: max_sessions={} ttl={}s max_sims={} max_upload={}B",
        config.max_sessions,
        config.session_ttl.as_secs(),
        config.max_sims,
        config.max_upload_bytes
    );

    let (router, store) = build_router(&config);

    // Background reaper drops idle guest sessions and frees their simulation threads.
    let reaper_store = Arc::clone(&store);
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(60));
        loop {
            interval.tick().await;
            let removed = reaper_store.reap_expired();
            if removed > 0 {
                eprintln!(
                    "reaped {removed} idle session(s), active={}",
                    reaper_store.session_count()
                );
            }
        }
    });

    let listener = tokio::net::TcpListener::bind(&config.bind)
        .await
        .unwrap_or_else(|e| panic!("failed to bind {}: {e}", config.bind));
    axum::serve(listener, router)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .expect("server error");
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
    eprintln!("Shutting down CrabLogic demo server...");
}
