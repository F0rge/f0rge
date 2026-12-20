use std::{io, net::Ipv4Addr};

use actix_web::HttpServer;
use firstout_backend::{api, app, application::startup, config::Config, state::AppState};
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
    actix_web::rt::System::new().block_on(
        HttpServer::new(move || app::create(state.clone()))
            .bind((Ipv4Addr::UNSPECIFIED, port))?
            .run(),
    )
}
