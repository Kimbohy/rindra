//! The assistant owns this process. The musician owns the independent player.
#![forbid(unsafe_code)]

#[cfg(target_os = "linux")]
mod server;

#[cfg(target_os = "linux")]
#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    use rmcp::ServiceExt;
    let mut args = std::env::args_os().skip(1);
    let (Some(path), None) = (args.next(), args.next()) else {
        return Err("Usage: rindra-mcp SOCKET_FROM_RINDRA_PLAY_INSPECT".into());
    };
    let service = server::Inspector::new(path.into())
        .serve(rmcp::transport::stdio_pipes())
        .await?;
    service.waiting().await?;
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn main() -> std::process::ExitCode {
    eprintln!("Rindra MCP currently supports local Linux playback only.");
    std::process::ExitCode::FAILURE
}
