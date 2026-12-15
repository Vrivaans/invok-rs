use chrono::Utc;
use std::net::SocketAddr;
use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

use invok_rs::config::AppConfig;
use invok_rs::db::{init_db, run_local_dev_bootstrap};
use invok_rs::routes::build_router;
use invok_rs::state::AppRuntime;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();

    let config = AppConfig::from_env();
    init_tracing(&config.log_format);

    tracing::info!(
        env = %config.env.as_str(),
        host = %config.host,
        port = config.port,
        base_url = %config.base_url,
        "Starting Invok Rust backend"
    );

    let db = init_db(&config).await?;
    run_local_dev_bootstrap(&db, &config).await?;

    let runtime = AppRuntime::build(config.clone(), db)?;
    let state = runtime.state.clone();
    let log_shutdown = runtime.log_batch_shutdown;

    state.tool_cache.preload_default().await;

    // Background rate-limiter eviction every 1h
    let rl = state.rate_limiter.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(3600));
        loop {
            interval.tick().await;
            rl.evict_expired(Utc::now());
        }
    });

    // Background expired sandbox cleanup every 1h
    let sandbox = state.sandbox_service.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(3600));
        loop {
            interval.tick().await;
            sandbox.cleanup_expired_sandboxes().await;
        }
    });

    // Background execution log retention job every 24h (disabled when retention_days <= 0)
    if config.analytics_retention_days > 0 {
        let analytics = state.analytics_service.clone();
        let retention_days = config.analytics_retention_days;
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(86400));
            loop {
                interval.tick().await;
                analytics.cleanup_old_logs(retention_days).await;
            }
        });
    }

    let app = build_router(state);
    let addr: SocketAddr = format!("{}:{}", config.host, config.port).parse()?;
    let listener = TcpListener::bind(addr).await?;

    tracing::info!(%addr, "Invok Rust listening");

    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await?;

    let _ = log_shutdown.send(());
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    tracing::info!("Invok Rust stopped cleanly");
    Ok(())
}

fn init_tracing(log_format: &str) {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("invok_rs=info,tower_http=info"));

    if log_format.eq_ignore_ascii_case("json") {
        tracing_subscriber::fmt()
            .with_env_filter(filter)
            .json()
            .init();
    } else {
        tracing_subscriber::fmt().with_env_filter(filter).init();
    }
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
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}
