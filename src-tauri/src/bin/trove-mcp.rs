use std::path::PathBuf;

use rmcp::{ServiceExt, transport::stdio};
use rust_api_client_lib::mcp::McpServer;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config_path = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("TROVE_MCP_CONFIG").map(PathBuf::from))
        .ok_or("usage: trove-mcp <config.json>")?;
    let server = McpServer::from_file(config_path);
    let running = server.serve(stdio()).await?;
    running.waiting().await?;
    Ok(())
}
