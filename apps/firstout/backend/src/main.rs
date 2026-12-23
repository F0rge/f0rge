use std::{io, net::Ipv4Addr, time::Duration};

use actix_web::HttpServer;
use firstout_backend::{
    api, app,
    application::{ops_commerce, startup},
    config::Config,
    infrastructure::catalogue_webhook::CatalogueWebhook,
    state::AppState,
};
use tracing_subscriber::{
    EnvFilter, Layer, filter::filter_fn, layer::SubscriberExt, util::SubscriberInitExt,
};

fn main() -> io::Result<()> {
    tracing_subscriber::registry()
        .with(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .with(
            tracing_subscriber::fmt::layer()
                .json()
                .with_filter(filter_fn(|metadata| {
                    // The SDK can trace whole MCP messages, including application data.
                    metadata.target() != "rmcp" && !metadata.target().starts_with("rmcp::")
                })),
        )
        .init();
    let config = Config::from_env().map_err(io::Error::other)?;
    let port = config.port;
    let state = AppState::production(config);
    // Before the runtime starts: these steps block.
    startup::run(&state).map_err(io::Error::other)?;
    api::mcp::verify_registration().map_err(io::Error::other)?;
    let worker_state = state.clone();
    let server =
        HttpServer::new(move || app::create(state.clone())).bind((Ipv4Addr::UNSPECIFIED, port))?;
    actix_web::rt::System::new().block_on(async move {
        let server = server.run();
        // One dispatcher per process, independent of the number of HTTP workers.
        match CatalogueWebhook::configured(worker_state.config()) {
            Ok(None) => {}
            Ok(Some(hook)) if ops_commerce::configured_company(worker_state.config()).is_ok() => {
                actix_web::rt::spawn(dispatch_catalogue_events(worker_state, hook));
            }
            _ => tracing::error!(
                "Catalogue notifications disabled: check webhook and Ops configuration"
            ),
        }
        server.await
    })
}

async fn dispatch_catalogue_events(state: AppState, hook: CatalogueWebhook) {
    // At most one outstanding request. Coalesce bursts while sleeping or delivering.
    // Leave failures durable, with capped backoff even if more writes arrive.
    const INTERVAL: u64 = 5;
    let mut delay = INTERVAL;
    loop {
        let (state, hook) = (state.clone(), hook.clone());
        let delivery = actix_web::web::block(move || {
            ops_commerce::deliver_catalogue_event(&state, |team, event| hook.notify(team, event))
        })
        .await;
        match delivery {
            Ok(Ok(sent)) => {
                if sent {
                    tracing::info!("Storefront catalogue change acknowledged");
                }
                delay = INTERVAL;
            }
            _ => {
                delay = (delay * 2).min(120);
                tracing::warn!(
                    retry_seconds = delay,
                    "Storefront catalogue change still pending"
                );
            }
        }
        actix_web::rt::time::sleep(Duration::from_secs(delay)).await;
    }
}
