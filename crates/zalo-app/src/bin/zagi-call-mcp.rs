//! Standalone stdio MCP server binary for Zagi Call (`zagi-call-mcp`).
//!
//! Connects Antigravity, Claude Code, Claude Desktop, and Hermes directly to Zagi Call's
//! encrypted SQLCipher database, Vietnamese FTS5 search, AI Relationship digests, and Todo scheduler.

use zalo_app::mcp::{run_stdio_server, McpContext};

#[tokio::main]
async fn main() {
    let ctx = McpContext::from_env();
    if let Err(err) = run_stdio_server(ctx).await {
        eprintln!("zagi-call-mcp error: {err}");
        std::process::exit(1);
    }
}
