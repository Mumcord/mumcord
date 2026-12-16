use std::net::SocketAddr;
use std::time::Duration;

use anyhow::Result;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;

fn local() -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], 0))
}

async fn closed_port() -> Result<SocketAddr> {
    let listener = TcpListener::bind(local()).await?;
    Ok(listener.local_addr()?)
}

#[tokio::test]
async fn client_is_disconnected_when_the_target_is_unreachable() -> Result<()> {
    let sim = netsim::start(local(), closed_port().await?, local()).await?;
    let mut client = TcpStream::connect(sim.proxy_addr).await?;
    let mut buf = [0u8; 8];
    let n = timeout(Duration::from_secs(5), client.read(&mut buf))
        .await?
        .unwrap_or(0);
    assert_eq!(n, 0);
    Ok(())
}

#[tokio::test]
async fn start_fails_when_the_control_address_is_taken() -> Result<()> {
    let taken = TcpListener::bind(local()).await?;
    let err = netsim::start(local(), closed_port().await?, taken.local_addr()?)
        .await
        .expect_err("must fail");
    assert!(
        format!("{err:#}").contains("bind control socket"),
        "{err:#}"
    );
    Ok(())
}

#[tokio::test]
async fn start_fails_when_the_listen_address_is_taken() -> Result<()> {
    let taken = TcpListener::bind(local()).await?;
    let err = netsim::start(taken.local_addr()?, closed_port().await?, local())
        .await
        .expect_err("must fail");
    assert!(format!("{err:#}").contains("bind TCP listener"), "{err:#}");
    Ok(())
}

#[tokio::test]
async fn send_command_reports_a_missing_reply_and_a_missing_proxy() -> Result<()> {
    let silent = TcpListener::bind(local()).await?;
    let addr = silent.local_addr()?;
    tokio::spawn(async move {
        while let Ok((stream, _)) = silent.accept().await {
            // Read the command before closing: closing with it unread resets the connection on
            // Windows instead of ending it.
            let mut command = String::new();
            let mut stream = BufReader::new(stream);
            let _ = stream.read_line(&mut command).await;
        }
    });
    let err = netsim::send_command(addr, "status")
        .await
        .expect_err("must fail");
    assert!(
        format!("{err:#}").contains("closed without a reply"),
        "{err:#}"
    );

    let err = netsim::send_command(closed_port().await?, "status")
        .await
        .expect_err("must fail");
    assert!(format!("{err:#}").contains("connect to control socket"));
    Ok(())
}
