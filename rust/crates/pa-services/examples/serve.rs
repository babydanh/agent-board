//! Serves the ported services of this crate on their own, for the TypeScript
//! conformance suites (`server/__tests__/conformance/*.test.ts`).
//!
//! Env: `PIXEL_AGENTS_RPC` (endpoint; a fresh one when unset),
//! `PIXEL_AGENTS_RPC_SECRET` (required), `PIXEL_AGENTS_RUST_SERVICES` (the
//! services to serve, as the host reads it), `PA_VOICE_GROQ_URL` (the fake
//! Groq the voice suite runs on loopback). Prints `READY <endpoint>` once
//! listening and exits when stdin closes, so a dead test runner never leaves
//! it behind.

use std::error::Error;

use pa_rpc::{Endpoint, Registry, RpcServer, Secret};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let secret = Secret::new(std::env::var("PIXEL_AGENTS_RPC_SECRET")?);
    let endpoint = match std::env::var("PIXEL_AGENTS_RPC") {
        Ok(value) => Endpoint::new(value),
        Err(_) => Endpoint::fresh()?,
    };
    let listed = std::env::var(pa_services::RUST_SERVICES_ENV).unwrap_or_default();
    let mut settings = pa_services::Settings::from_env();
    if let Ok(url) = std::env::var("PA_VOICE_GROQ_URL") {
        settings.groq_url = url;
    }
    let registry = pa_services::register_with(Registry::new(), &listed, &settings);
    let _server = RpcServer::serve(&endpoint, secret, registry)?;

    let mut stdout = tokio::io::stdout();
    stdout
        .write_all(format!("READY {}\n", endpoint.as_str()).as_bytes())
        .await?;
    stdout.flush().await?;
    let mut sink = Vec::new();
    tokio::io::stdin().read_to_end(&mut sink).await?;
    Ok(())
}
