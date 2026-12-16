//! Local TCP+UDP forwarding proxy that can degrade the UDP path and cut TCP
//! connections at runtime. Pure userspace: no root, no iptables.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use rand::RngExt;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::watch;

const MAX_DATAGRAM: usize = 65_536;
/// A UDP client session is dropped after this long without upstream traffic.
const UDP_SESSION_IDLE: Duration = Duration::from_secs(120);

/// Runtime-adjustable impairments, shared by all proxy tasks.
#[derive(Debug)]
pub struct Controls {
    /// Loss in hundredths of a percent, client -> server.
    loss_up: AtomicU32,
    /// Loss in hundredths of a percent, server -> client.
    loss_down: AtomicU32,
    latency_ms: AtomicU32,
    jitter_ms: AtomicU32,
    udp_blocked: AtomicBool,
    /// Simulated server outage: open TCP connections are cut, new ones are closed right after
    /// the accept, and all UDP is dropped.
    down: AtomicBool,
    kill_epoch: watch::Sender<u64>,
}

impl Controls {
    fn new() -> Self {
        Self {
            loss_up: AtomicU32::new(0),
            loss_down: AtomicU32::new(0),
            latency_ms: AtomicU32::new(0),
            jitter_ms: AtomicU32::new(0),
            udp_blocked: AtomicBool::new(false),
            down: AtomicBool::new(false),
            kill_epoch: watch::channel(0).0,
        }
    }

    fn set_loss(&self, dir: &str, pct: f64) -> Result<()> {
        if !(0.0..=100.0).contains(&pct) {
            bail!("loss must be between 0 and 100");
        }
        let hundredths = (pct * 100.0).round() as u32;
        match dir {
            "up" => self.loss_up.store(hundredths, Ordering::Relaxed),
            "down" => self.loss_down.store(hundredths, Ordering::Relaxed),
            "both" => {
                self.loss_up.store(hundredths, Ordering::Relaxed);
                self.loss_down.store(hundredths, Ordering::Relaxed);
            }
            _ => bail!("direction must be up, down or both"),
        }
        Ok(())
    }

    /// Cuts every currently open TCP connection. New ones are still accepted.
    pub fn kill_tcp(&self) {
        self.kill_epoch.send_modify(|e| *e += 1);
    }

    fn set_down(&self, down: bool) {
        self.down.store(down, Ordering::Relaxed);
        if down {
            self.kill_tcp();
        }
    }

    fn is_down(&self) -> bool {
        self.down.load(Ordering::Relaxed)
    }

    /// Whether a UDP packet is dropped: blocked, server down, or lost by chance.
    fn drops_udp(&self, loss: &AtomicU32) -> bool {
        self.udp_blocked.load(Ordering::Relaxed) || self.is_down() || self.drops(loss)
    }

    fn drops(&self, loss: &AtomicU32) -> bool {
        let hundredths = loss.load(Ordering::Relaxed);
        hundredths > 0 && rand::rng().random_range(0..10_000) < hundredths
    }

    fn delay(&self) -> Duration {
        let jitter = self.jitter_ms.load(Ordering::Relaxed);
        let extra = if jitter > 0 {
            rand::rng().random_range(0..=jitter)
        } else {
            0
        };
        Duration::from_millis(u64::from(self.latency_ms.load(Ordering::Relaxed) + extra))
    }

    fn status(&self) -> String {
        format!(
            "loss-up={} loss-down={} latency={} jitter={} block-udp={} down={}",
            f64::from(self.loss_up.load(Ordering::Relaxed)) / 100.0,
            f64::from(self.loss_down.load(Ordering::Relaxed)) / 100.0,
            self.latency_ms.load(Ordering::Relaxed),
            self.jitter_ms.load(Ordering::Relaxed),
            self.udp_blocked.load(Ordering::Relaxed),
            self.is_down(),
        )
    }

    /// Applies one control line and returns the reply text (without "ok"/"err").
    fn apply(&self, line: &str) -> Result<String> {
        let words: Vec<&str> = line.split_whitespace().collect();
        match words.as_slice() {
            ["loss", dir, pct] => self.set_loss(dir, pct.parse().context("invalid percentage")?)?,
            ["loss", pct] => self.set_loss("both", pct.parse().context("invalid percentage")?)?,
            ["latency", ms] => self.latency_ms.store(
                ms.parse().context("invalid milliseconds")?,
                Ordering::Relaxed,
            ),
            ["jitter", ms] => self.jitter_ms.store(
                ms.parse().context("invalid milliseconds")?,
                Ordering::Relaxed,
            ),
            ["block-udp", "on"] => self.udp_blocked.store(true, Ordering::Relaxed),
            ["block-udp", "off"] => self.udp_blocked.store(false, Ordering::Relaxed),
            ["kill-tcp"] => self.kill_tcp(),
            ["down", "on"] => self.set_down(true),
            ["down", "off"] => self.set_down(false),
            ["reset"] => {
                self.set_loss("both", 0.0)?;
                self.latency_ms.store(0, Ordering::Relaxed);
                self.jitter_ms.store(0, Ordering::Relaxed);
                self.udp_blocked.store(false, Ordering::Relaxed);
                self.down.store(false, Ordering::Relaxed);
            }
            ["status"] => {}
            _ => bail!(
                "unknown command; use: loss [up|down|both] <pct> | latency <ms> | jitter <ms> | \
                 block-udp on|off | kill-tcp | down on|off | reset | status"
            ),
        }
        Ok(self.status())
    }
}

/// A running proxy. Dropping it does not stop the tasks; they end with the runtime.
#[derive(Debug)]
pub struct Netsim {
    pub proxy_addr: SocketAddr,
    pub control_addr: SocketAddr,
    pub controls: Arc<Controls>,
}

/// Starts the proxy on `listen` (TCP and UDP, same port) and the control socket on `control`.
/// A port of 0 in `listen` picks a free port that is valid for both protocols. On Windows the
/// TCP port can land in a range Hyper-V reserves for UDP (os error 10013), so that pick is tried
/// again.
pub async fn start(listen: SocketAddr, target: SocketAddr, control: SocketAddr) -> Result<Netsim> {
    let controls = Arc::new(Controls::new());
    let (tcp, proxy_addr, udp) = bind_proxy(listen).await?;
    let udp = Arc::new(udp);
    let ctl = TcpListener::bind(control)
        .await
        .context("bind control socket")?;
    let control_addr = ctl.local_addr()?;

    tokio::spawn(tcp_accept_loop(tcp, target, controls.clone()));
    tokio::spawn(udp_loop(udp, target, controls.clone()));
    tokio::spawn(control_loop(ctl, controls.clone()));
    Ok(Netsim {
        proxy_addr,
        control_addr,
        controls,
    })
}

/// Binds the proxy's TCP and UDP sockets on one port. A port of 0 is asked for again when the
/// number the OS gave TCP is not bindable for UDP.
async fn bind_proxy(listen: SocketAddr) -> Result<(TcpListener, SocketAddr, UdpSocket)> {
    let attempts = if listen.port() == 0 { 20 } else { 1 };
    let mut last = None;
    for _ in 0..attempts {
        let tcp = TcpListener::bind(listen)
            .await
            .context("bind TCP listener")?;
        let proxy_addr = tcp.local_addr()?;
        match UdpSocket::bind(proxy_addr).await {
            Ok(udp) => return Ok((tcp, proxy_addr, udp)),
            Err(e) if attempts > 1 && udp_port_rejected(&e) => last = Some(e),
            Err(e) => return Err(e).context("bind UDP socket"),
        }
    }
    Err(last.expect("at least one attempt")).context("bind UDP socket")
}

/// Windows refuses a UDP bind on a port Hyper-V has reserved (WSAEACCES, 10013). A port taken
/// between the two binds is the same kind of miss.
fn udp_port_rejected(err: &std::io::Error) -> bool {
    err.raw_os_error() == Some(10013)
        || matches!(
            err.kind(),
            std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::AddrInUse
        )
}

async fn tcp_accept_loop(listener: TcpListener, target: SocketAddr, controls: Arc<Controls>) {
    loop {
        let (client, peer) = match listener.accept().await {
            Ok(c) => c,
            Err(e) => {
                tracing::error!("TCP accept failed: {e}");
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        if controls.is_down() {
            tracing::debug!("TCP connection from {peer} refused: server down");
            continue;
        }
        let mut kill = controls.kill_epoch.subscribe();
        tokio::spawn(async move {
            let result = tokio::select! {
                r = tcp_forward(client, target) => r,
                _ = kill.changed() => {
                    tracing::info!("TCP connection from {peer} killed");
                    return;
                }
            };
            if let Err(e) = result {
                tracing::debug!("TCP connection from {peer} ended: {e}");
            }
        });
    }
}

async fn tcp_forward(mut client: TcpStream, target: SocketAddr) -> Result<()> {
    let mut server = TcpStream::connect(target)
        .await
        .context("connect to target")?;
    tokio::io::copy_bidirectional(&mut client, &mut server).await?;
    Ok(())
}

type Sessions = Arc<Mutex<HashMap<SocketAddr, Arc<UdpSocket>>>>;

/// Sends `data` after the configured delay without blocking the caller or reordering
/// more than the jitter implies.
fn send_later(delay: Duration, data: Vec<u8>, socket: Arc<UdpSocket>, to: Option<SocketAddr>) {
    tokio::spawn(async move {
        if !delay.is_zero() {
            tokio::time::sleep(delay).await;
        }
        let result = match to {
            Some(addr) => socket.send_to(&data, addr).await,
            None => socket.send(&data).await,
        };
        if let Err(e) = result {
            tracing::debug!("UDP send failed: {e}");
        }
    });
}

async fn udp_loop(socket: Arc<UdpSocket>, target: SocketAddr, controls: Arc<Controls>) {
    let sessions: Sessions = Arc::default();
    let mut buf = vec![0u8; MAX_DATAGRAM];
    loop {
        let (len, client) = match socket.recv_from(&mut buf).await {
            Ok(r) => r,
            Err(e) => {
                tracing::debug!("UDP recv failed: {e}");
                continue;
            }
        };
        if controls.drops_udp(&controls.loss_up) {
            continue;
        }
        let existing = sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&client)
            .cloned();
        let upstream = match existing {
            Some(u) => u,
            None => match new_session(&socket, target, client, &controls, &sessions).await {
                Ok(u) => u,
                Err(e) => {
                    tracing::error!("UDP session for {client} failed: {e:#}");
                    continue;
                }
            },
        };
        send_later(controls.delay(), buf[..len].to_vec(), upstream, None);
    }
}

async fn new_session(
    front: &Arc<UdpSocket>,
    target: SocketAddr,
    client: SocketAddr,
    controls: &Arc<Controls>,
    sessions: &Sessions,
) -> Result<Arc<UdpSocket>> {
    let bind: SocketAddr = if target.is_ipv4() {
        "0.0.0.0:0"
    } else {
        "[::]:0"
    }
    .parse()?;
    let upstream = Arc::new(UdpSocket::bind(bind).await?);
    upstream.connect(target).await?;
    sessions
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(client, upstream.clone());

    let (front, controls, sessions, up) = (
        front.clone(),
        controls.clone(),
        sessions.clone(),
        upstream.clone(),
    );
    tokio::spawn(async move {
        let mut buf = vec![0u8; MAX_DATAGRAM];
        loop {
            let len = match tokio::time::timeout(UDP_SESSION_IDLE, up.recv(&mut buf)).await {
                Ok(Ok(len)) => len,
                Ok(Err(e)) => {
                    tracing::debug!("UDP upstream recv for {client} failed: {e}");
                    continue;
                }
                Err(_) => break,
            };
            if controls.drops_udp(&controls.loss_down) {
                continue;
            }
            send_later(
                controls.delay(),
                buf[..len].to_vec(),
                front.clone(),
                Some(client),
            );
        }
        sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&client);
    });
    Ok(upstream)
}

async fn control_loop(listener: TcpListener, controls: Arc<Controls>) {
    loop {
        let (stream, _) = match listener.accept().await {
            Ok(c) => c,
            Err(e) => {
                tracing::error!("control accept failed: {e}");
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let controls = controls.clone();
        tokio::spawn(async move {
            if let Err(e) = control_session(stream, &controls).await {
                tracing::debug!("control session ended: {e}");
            }
        });
    }
}

async fn control_session(stream: TcpStream, controls: &Controls) -> Result<()> {
    let (read, mut write) = stream.into_split();
    let mut lines = BufReader::new(read).lines();
    while let Some(line) = lines.next_line().await? {
        let reply = match controls.apply(&line) {
            Ok(text) => format!("ok {text}\n"),
            Err(e) => format!("err {e:#}\n"),
        };
        write.write_all(reply.as_bytes()).await?;
    }
    Ok(())
}

/// Sends one command line to a running proxy's control socket and returns its reply.
pub async fn send_command(control: SocketAddr, command: &str) -> Result<String> {
    let stream = TcpStream::connect(control)
        .await
        .context("connect to control socket")?;
    let (read, mut write) = stream.into_split();
    write.write_all(format!("{command}\n").as_bytes()).await?;
    let reply = BufReader::new(read)
        .lines()
        .next_line()
        .await?
        .context("control socket closed without a reply")?;
    Ok(reply)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    use super::{Controls, udp_port_rejected};

    #[test]
    fn a_windows_excluded_udp_port_is_retried() {
        let excluded = std::io::Error::from_raw_os_error(10013);
        assert!(udp_port_rejected(&excluded));
        let busy = std::io::Error::from(std::io::ErrorKind::AddrInUse);
        assert!(udp_port_rejected(&busy));
        let other = std::io::Error::from(std::io::ErrorKind::ConnectionRefused);
        assert!(!udp_port_rejected(&other));
    }

    #[test]
    fn loss_commands_set_the_requested_direction() {
        let c = Controls::new();
        let reply = c.apply("loss up 12.5").unwrap();
        assert!(reply.contains("loss-up=12.5 loss-down=0 "), "{reply}");
        let reply = c.apply("loss down 3").unwrap();
        assert!(reply.contains("loss-up=12.5 loss-down=3 "), "{reply}");
        let reply = c.apply("loss 7").unwrap();
        assert!(reply.contains("loss-up=7 loss-down=7 "), "{reply}");
        let reply = c.apply("loss both 1").unwrap();
        assert!(reply.contains("loss-up=1 loss-down=1 "), "{reply}");
    }

    #[test]
    fn invalid_commands_are_rejected_with_a_reason() {
        let c = Controls::new();
        let err = |line: &str| c.apply(line).unwrap_err().to_string();
        assert_eq!(err("loss up 101"), "loss must be between 0 and 100");
        assert_eq!(err("loss up -1"), "loss must be between 0 and 100");
        assert_eq!(err("loss sideways 5"), "direction must be up, down or both");
        assert_eq!(err("loss up abc"), "invalid percentage");
        assert_eq!(err("latency fast"), "invalid milliseconds");
        assert_eq!(err("jitter -3"), "invalid milliseconds");
        assert!(err("explode").starts_with("unknown command"));
        assert!(err("").starts_with("unknown command"));
    }

    #[test]
    fn latency_jitter_and_block_show_in_the_status() {
        let c = Controls::new();
        c.apply("latency 40").unwrap();
        c.apply("jitter 10").unwrap();
        let reply = c.apply("block-udp on").unwrap();
        assert!(
            reply.contains("latency=40 jitter=10 block-udp=true"),
            "{reply}"
        );
        let reply = c.apply("block-udp off").unwrap();
        assert!(reply.contains("block-udp=false"), "{reply}");
        assert_eq!(c.apply("status").unwrap(), c.status());
    }

    #[test]
    fn reset_clears_every_impairment() {
        let c = Controls::new();
        for line in [
            "loss 50",
            "latency 9",
            "jitter 4",
            "block-udp on",
            "down on",
        ] {
            c.apply(line).unwrap();
        }
        let reply = c.apply("reset").unwrap();
        assert_eq!(
            reply,
            "loss-up=0 loss-down=0 latency=0 jitter=0 block-udp=false down=false"
        );
    }

    #[test]
    fn down_cuts_tcp_and_drops_udp_until_switched_off() {
        let c = Controls::new();
        let epoch = c.kill_epoch.subscribe();
        assert!(!c.drops_udp(&c.loss_up));
        c.apply("down on").unwrap();
        assert!(c.is_down());
        assert!(c.drops_udp(&c.loss_up));
        assert_eq!(*epoch.borrow(), 1);
        c.apply("kill-tcp").unwrap();
        assert_eq!(*epoch.borrow(), 2);
        c.apply("down off").unwrap();
        assert!(!c.drops_udp(&c.loss_up));
        assert_eq!(*epoch.borrow(), 2);
    }

    #[test]
    fn full_loss_always_drops_and_zero_loss_never() {
        let c = Controls::new();
        c.apply("loss up 100").unwrap();
        assert!((0..200).all(|_| c.drops(&c.loss_up)));
        assert!((0..200).all(|_| !c.drops(&c.loss_down)));
    }

    #[test]
    fn delay_stays_within_latency_plus_jitter() {
        let c = Controls::new();
        assert_eq!(c.delay(), Duration::ZERO);
        c.latency_ms.store(20, Ordering::Relaxed);
        assert_eq!(c.delay(), Duration::from_millis(20));
        c.jitter_ms.store(5, Ordering::Relaxed);
        assert!((0..200).all(|_| {
            let d = c.delay();
            d >= Duration::from_millis(20) && d <= Duration::from_millis(25)
        }));
    }
}
