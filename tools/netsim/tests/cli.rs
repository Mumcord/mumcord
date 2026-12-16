use std::net::SocketAddr;
use std::process::{Command, Stdio};

use anyhow::Result;

const BIN: &str = env!("CARGO_BIN_EXE_netsim");

fn free_addr() -> Result<SocketAddr> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    Ok(listener.local_addr()?)
}

/// Runs the binary's `ctl` subcommand off the async runtime and returns (success, stdout).
async fn ctl(control: SocketAddr, words: &[&str]) -> Result<(bool, String)> {
    let words: Vec<String> = words.iter().map(ToString::to_string).collect();
    let out = tokio::task::spawn_blocking(move || {
        Command::new(BIN)
            .args(["ctl", "--control", &control.to_string()])
            .args(words)
            .stderr(Stdio::null())
            .output()
    })
    .await??;
    Ok((
        out.status.success(),
        String::from_utf8(out.stdout)?.trim().to_owned(),
    ))
}

#[tokio::test]
async fn ctl_prints_the_reply_and_fails_on_rejected_commands() -> Result<()> {
    let target = free_addr()?;
    let sim = netsim::start("127.0.0.1:0".parse()?, target, "127.0.0.1:0".parse()?).await?;

    let (ok, out) = ctl(sim.control_addr, &["loss", "up", "20"]).await?;
    assert!(ok);
    assert!(out.starts_with("ok loss-up=20 loss-down=0 "), "{out}");

    let (ok, out) = ctl(sim.control_addr, &["bogus"]).await?;
    assert!(!ok);
    assert!(out.starts_with("err unknown command"), "{out}");
    Ok(())
}

#[tokio::test]
async fn ctl_fails_when_no_proxy_is_listening() -> Result<()> {
    let (ok, out) = ctl(free_addr()?, &["status"]).await?;
    assert!(!ok);
    assert!(out.is_empty());
    Ok(())
}

// Unix only: `netsim run` stops on Ctrl-C (`tokio::signal::ctrl_c`) and has no stop command.
// Windows has no way to send Ctrl-C to one child process; the console event would reach every
// process on the console, the test runner included.
#[cfg(unix)]
#[tokio::test]
async fn run_serves_the_control_socket_until_interrupted() -> Result<()> {
    use std::time::Duration;

    let control = free_addr()?;
    let mut child = Command::new(BIN)
        .args(["run", "--listen", "127.0.0.1:0", "--target"])
        .arg(free_addr()?.to_string())
        .args(["--control", &control.to_string()])
        .stderr(Stdio::null())
        .spawn()?;

    // The process needs a moment to bind; retry the connect instead of sleeping a fixed time.
    let mut reply = None;
    for _ in 0..200 {
        if let Ok(r) = netsim::send_command(control, "latency 15").await {
            reply = Some(r);
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let reply = reply.expect("proxy never accepted a control connection");
    assert!(
        reply.starts_with("ok ") && reply.contains("latency=15"),
        "{reply}"
    );

    // SIGINT lets the process leave through its normal exit path.
    let status = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()?;
    assert!(status.success());
    let exit = tokio::task::spawn_blocking(move || child.wait()).await??;
    assert!(exit.success());
    Ok(())
}
