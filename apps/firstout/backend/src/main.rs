use std::{io, net::Ipv4Addr};

use actix_web::HttpServer;
use firstout_backend::{app, application::startup, config::Config, state::AppState};
use tracing_subscriber::EnvFilter;

fn main() -> io::Result<()> {
    tracing_subscriber::fmt()
        .json()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();
    let config = Config::from_env().map_err(io::Error::other)?;
    let port = config.port;
    let state = AppState::production(config);
    // Before the runtime starts: these steps block.
    startup::run(&state).map_err(io::Error::other)?;
    actix_web::rt::System::new().block_on(
        HttpServer::new(move || app::create(state.clone()))
            .bind((Ipv4Addr::UNSPECIFIED, port))?
            .run(),
    )
}
