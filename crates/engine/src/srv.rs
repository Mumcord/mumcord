//! DNS SRV lookup for Mumble servers (issue #859).
//!
//! A server may publish its real host and port as `_mumble._tcp.<domain>`, so users can join it
//! by entering just the domain. The official Mumble client resolves these records; Mumcord does
//! the same for addresses that use the default port. An explicit, non-default port always wins.
//!
//! Only where the client opens its sockets changes: the saved server, its certificate trust and
//! its identity stay tied to the address the user entered.
//!
//! The records come from the application the engine runs in when it has set its own lookup with
//! [`set_lookup`] (the phones, where only the app can ask the system's DNS servers), otherwise
//! from the system resolver where the `system-dns` feature is on. Without either, the address is
//! used as entered.

use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use futures_util::future::BoxFuture;
use hickory_resolver::TokioResolver;
use hickory_resolver::config::{ConnectionConfig, NameServerConfig, ResolverConfig};
use hickory_resolver::net::NetError;
use hickory_resolver::net::runtime::TokioRuntimeProvider;
use hickory_resolver::proto::op::Message;
pub use hickory_resolver::proto::rr::rdata::SRV;
use hickory_resolver::proto::rr::{RData, Record};
use hickory_resolver::proto::serialize::binary::{BinDecodable, BinDecoder};
use mumble_client_protocol::ConnectError;
use mumcord_store::DEFAULT_PORT;
use ring::rand::{SecureRandom, SystemRandom};

/// Upper bound for the SRV lookup; a slow or broken DNS server must not hold up the connect
/// for long, the plain address is tried afterwards.
const LOOKUP_TIMEOUT: Duration = Duration::from_secs(3);

/// The application's own lookup, see [`set_lookup`].
type HostLookup = Arc<dyn Fn(String) -> BoxFuture<'static, anyhow::Result<Vec<SRV>>> + Send + Sync>;

/// One lookup for the whole process: the DNS servers it stands for belong to the device, not to
/// one engine, and the server list's queries look records up without an engine at hand.
static HOST_LOOKUP: Mutex<Option<HostLookup>> = Mutex::new(None);

/// Lets the application the engine runs in answer the SRV lookup, for platforms whose DNS
/// servers only the app itself can ask (Android and iOS).
///
/// `lookup` gets the fully qualified name to ask for (`_mumble._tcp.example.org.`) and resolves
/// to the SRV records the system's resolver has for it, in any order and empty when there are
/// none. [`records_in_answer`] and [`record_from_rdata`] read them out of what the system
/// returns. It must not block the thread it is called on.
///
/// The engine still decides which addresses are looked up, orders the records and waits no
/// longer than its own timeout, after which the lookup is dropped. A lookup that fails, takes
/// too long or finds nothing means the address is used as entered.
///
/// A lookup set earlier is replaced; the new one is used from the next connect on.
pub fn set_lookup<F, Fut>(lookup: F)
where
    F: Fn(String) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = anyhow::Result<Vec<SRV>>> + Send + 'static,
{
    *host_lookup() = Some(boxed(lookup));
}

/// Removes the lookup set with [`set_lookup`]: the engine asks its own resolver again, where it
/// has one.
pub fn clear_lookup() {
    *host_lookup() = None;
}

fn host_lookup() -> std::sync::MutexGuard<'static, Option<HostLookup>> {
    HOST_LOOKUP.lock().unwrap_or_else(PoisonError::into_inner)
}

fn boxed<F, Fut>(lookup: F) -> HostLookup
where
    F: Fn(String) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = anyhow::Result<Vec<SRV>>> + Send + 'static,
{
    Arc::new(move |name| Box::pin(lookup(name)))
}

/// Who answers the lookup.
enum Source {
    Host(HostLookup),
    Resolver(Box<TokioResolver>),
}

/// Where a connection is actually opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Target {
    pub host: String,
    pub port: u16,
}

/// The hosts to try for `host:port`, best first: the targets of its `_mumble._tcp` SRV records
/// when the port is the default one and records exist, otherwise just `host:port`. Never empty.
pub(crate) async fn targets(host: &str, port: u16) -> Vec<Target> {
    if !wants_lookup(host, port) {
        return direct(host, port);
    }
    targets_via(source().as_ref(), host, port).await
}

/// [`targets`] with a given source; `None` when there is nobody to ask.
async fn targets_via(source: Option<&Source>, host: &str, port: u16) -> Vec<Target> {
    let found = match source {
        Some(source) if wants_lookup(host, port) => lookup(source, host).await,
        _ => Vec::new(),
    };
    if found.is_empty() {
        direct(host, port)
    } else {
        found
    }
}

fn direct(host: &str, port: u16) -> Vec<Target> {
    vec![Target {
        host: host.to_owned(),
        port,
    }]
}

/// Who to ask: the application's lookup when it set one, otherwise the system resolver, built
/// per lookup so a changed network (other DNS servers) is picked up on reconnect. Debug builds
/// can point it at a local DNS fixture for the live tests, which then answers instead of both.
fn source() -> Option<Source> {
    let host = host_lookup().clone();
    let built = match (crate::test_hooks::dns_server(), host) {
        (Some(server), _) => resolver_at(server),
        (None, Some(lookup)) => return Some(Source::Host(lookup)),
        #[cfg(feature = "system-dns")]
        (None, None) => TokioResolver::builder_tokio().and_then(|builder| builder.build()),
        // Builds without the system resolver (the phones) do no SRV lookup unless the
        // application answers it: the address is used as entered.
        #[cfg(not(feature = "system-dns"))]
        (None, None) => return None,
    };
    match built {
        Ok(resolver) => Some(Source::Resolver(Box::new(resolver))),
        Err(e) => {
            tracing::debug!(error = %e, "no DNS configuration; skipping the SRV lookup");
            None
        }
    }
}

/// A resolver that asks only the DNS server at `server`.
fn resolver_at(server: SocketAddr) -> Result<TokioResolver, NetError> {
    let mut connection = ConnectionConfig::udp();
    connection.port = server.port();
    let name_server = NameServerConfig::new(server.ip(), true, vec![connection]);
    TokioResolver::builder_with_config(
        ResolverConfig::from_name_servers(vec![name_server]),
        TokioRuntimeProvider::default(),
    )
    .build()
}

/// Whether a connect failed before it reached a Mumble server at the target, so the next SRV
/// target is worth a try. Any other failure (certificate, password, refusal) is final.
pub(crate) fn unreachable(err: &ConnectError) -> bool {
    matches!(
        err,
        ConnectError::Resolve(_) | ConnectError::Io(_) | ConnectError::Timeout
    )
}

/// Only a host name entered without a port (stored as the default port) gets a lookup. IP
/// addresses and `localhost` never have SRV records worth asking DNS for.
fn wants_lookup(host: &str, port: u16) -> bool {
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    port == DEFAULT_PORT
        && !host.is_empty()
        && bare.parse::<IpAddr>().is_err()
        && !host.eq_ignore_ascii_case("localhost")
}

/// The ordered targets of `_mumble._tcp.<host>`; empty when there are none or the lookup failed.
async fn lookup(source: &Source, host: &str) -> Vec<Target> {
    let name = format!("_mumble._tcp.{}.", host.trim_end_matches('.'));
    match tokio::time::timeout(LOOKUP_TIMEOUT, records(source, name)).await {
        Ok(records) => order(records, &mut random_below),
        Err(_) => {
            tracing::debug!("the SRV lookup timed out; using the address as entered");
            Vec::new()
        }
    }
}

/// The SRV records `source` has for `name`; empty when there are none or it could not tell.
async fn records(source: &Source, name: String) -> Vec<SRV> {
    let answer = match source {
        Source::Host(lookup) => lookup(name).await,
        Source::Resolver(resolver) => match resolver.srv_lookup(name).await {
            Ok(lookup) => Ok(srv_records(lookup.answers())),
            Err(e) if e.is_no_records_found() => Ok(Vec::new()),
            Err(e) => Err(e.into()),
        },
    };
    answer.unwrap_or_else(|e| {
        tracing::debug!(error = %e, "the SRV lookup failed; using the address as entered");
        Vec::new()
    })
}

fn srv_records(records: &[Record]) -> Vec<SRV> {
    records
        .iter()
        .filter_map(|record| match &record.data {
            RData::SRV(srv) => Some(srv.clone()),
            _ => None,
        })
        .collect()
}

/// The SRV records in the answer section of a raw DNS response message, which is what Android's
/// `DnsResolver.rawQuery` hands back. The bytes are untrusted: anything that is not a complete,
/// well-formed message is an error.
pub fn records_in_answer(message: &[u8]) -> anyhow::Result<Vec<SRV>> {
    Ok(srv_records(&Message::from_bytes(message)?.answers))
}

/// One SRV record from its record data (priority, weight, port and target in wire format), which
/// is what iOS's `DNSServiceQueryRecord` hands back for each record. The bytes are untrusted:
/// too few, too many or malformed ones are an error.
pub fn record_from_rdata(rdata: &[u8]) -> anyhow::Result<SRV> {
    let mut decoder = BinDecoder::new(rdata);
    let record = SRV::read(&mut decoder)?;
    anyhow::ensure!(
        decoder.is_empty(),
        "{} bytes left over after the SRV record",
        decoder.len()
    );
    Ok(record)
}

/// RFC 2782 order: lowest priority first; within one priority a weighted random order, where a
/// record of weight 0 only comes after the weighted ones. `random(n)` returns a value below `n`.
fn order(mut records: Vec<SRV>, random: &mut impl FnMut(u32) -> u32) -> Vec<Target> {
    // A target of "." means the service is not offered under this name; the address as entered
    // is tried instead, which is what the user would get without the record.
    records.retain(|record| !record.target.is_root());
    records.sort_by_key(|record| record.priority);
    let mut ordered = Vec::with_capacity(records.len());
    for group in records.chunk_by(|a, b| a.priority == b.priority) {
        let mut group: Vec<&SRV> = group.iter().collect();
        while !group.is_empty() {
            let total: u32 = group.iter().map(|r| u32::from(r.weight)).sum();
            let index = if total == 0 {
                0
            } else {
                let mut pick = random(total);
                group
                    .iter()
                    .position(|r| {
                        let weight = u32::from(r.weight);
                        if pick < weight {
                            true
                        } else {
                            pick -= weight;
                            false
                        }
                    })
                    .unwrap_or(0)
            };
            let record = group.remove(index);
            ordered.push(Target {
                host: record.target.to_ascii().trim_end_matches('.').to_owned(),
                port: record.port,
            });
        }
    }
    ordered
}

/// A value below `bound` (> 0). Only spreads load between equal servers, so a failing random
/// source just picks the first one.
fn random_below(bound: u32) -> u32 {
    let mut bytes = [0u8; 4];
    if SystemRandom::new().fill(&mut bytes).is_err() {
        return 0;
    }
    u32::from_le_bytes(bytes) % bound
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use hickory_resolver::proto::op::{OpCode, ResponseCode};
    use hickory_resolver::proto::rr::Name;
    use hickory_resolver::proto::rr::rdata::A;
    use hickory_resolver::proto::serialize::binary::BinEncodable;
    use tokio::net::UdpSocket;

    use super::*;

    fn srv(priority: u16, weight: u16, port: u16, target: &str) -> SRV {
        SRV::new(
            priority,
            weight,
            port,
            Name::from_ascii(target).expect("name"),
        )
    }

    fn target(host: &str, port: u16) -> Target {
        Target {
            host: host.to_owned(),
            port,
        }
    }

    /// A local DNS server that answers every SRV query for `_mumble._tcp.<zone>.` with `records`
    /// and everything else with NXDOMAIN. No public DNS is involved.
    async fn dns_fixture(zone: &'static str, records: Vec<SRV>) -> SocketAddr {
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .expect("bind");
        let addr = socket.local_addr().expect("addr");
        tokio::spawn(async move {
            let mut buffer = [0u8; 1500];
            loop {
                let Ok((len, from)) = socket.recv_from(&mut buffer).await else {
                    return;
                };
                let Ok(query) = Message::from_bytes(&buffer[..len]) else {
                    continue;
                };
                let mut reply = Message::response(query.metadata.id, query.metadata.op_code);
                reply.metadata.recursion_desired = query.metadata.recursion_desired;
                reply.metadata.recursion_available = true;
                reply.add_queries(query.queries.clone());
                let asked = query.queries.first().map(|q| q.name().clone());
                let wanted = Name::from_ascii(format!("_mumble._tcp.{zone}.")).expect("name");
                match asked {
                    Some(name) if name == wanted && !records.is_empty() => {
                        for record in &records {
                            reply.add_answer(Record::from_rdata(
                                name.clone(),
                                60,
                                RData::SRV(record.clone()),
                            ));
                        }
                    }
                    _ => {
                        reply.metadata.response_code = ResponseCode::NXDomain;
                    }
                }
                let bytes = reply.to_bytes().expect("encode");
                let _ = socket.send_to(&bytes, from).await;
            }
        });
        addr
    }

    fn resolver_for(dns: SocketAddr) -> Source {
        Source::Resolver(Box::new(resolver_at(dns).expect("resolver")))
    }

    /// The names an application's lookup was asked for.
    type Asked = Arc<Mutex<Vec<String>>>;

    /// A source that answers like an application's lookup: it notes the name it was asked for and
    /// gives `answer`.
    fn host_source(answer: fn() -> anyhow::Result<Vec<SRV>>) -> (Source, Asked) {
        let asked = Asked::default();
        let noted = asked.clone();
        let lookup = boxed(move |name| {
            noted.lock().expect("lock").push(name);
            async move { answer() }
        });
        (Source::Host(lookup), asked)
    }

    /// The tests that set or read the process-wide lookup run one after the other.
    static HOST_LOOKUP_TESTS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    /// A response message with `records` as its answers, the way a resolver would send it.
    fn answer_message(records: &[SRV]) -> Message {
        let name = Name::from_ascii("_mumble._tcp.srv.test.").expect("name");
        let mut reply = Message::response(7, OpCode::Query);
        for record in records {
            reply.add_answer(Record::from_rdata(
                name.clone(),
                60,
                RData::SRV(record.clone()),
            ));
        }
        reply
    }

    #[test]
    fn only_host_names_on_the_default_port_are_looked_up() {
        assert!(wants_lookup("example.org", DEFAULT_PORT));
        assert!(!wants_lookup("example.org", 12345));
        assert!(!wants_lookup("192.0.2.1", DEFAULT_PORT));
        assert!(!wants_lookup("2001:db8::1", DEFAULT_PORT));
        assert!(!wants_lookup("[2001:db8::1]", DEFAULT_PORT));
        assert!(!wants_lookup("localhost", DEFAULT_PORT));
        assert!(!wants_lookup("", DEFAULT_PORT));
    }

    #[test]
    fn lower_priority_comes_first() {
        let records = vec![
            srv(20, 0, 3, "backup.example.org."),
            srv(10, 0, 1, "main.example.org."),
        ];
        assert_eq!(
            order(records, &mut |_| 0),
            vec![
                target("main.example.org", 1),
                target("backup.example.org", 3)
            ]
        );
    }

    #[test]
    fn weight_decides_within_one_priority() {
        let records = vec![
            srv(10, 1, 1, "light.example.org."),
            srv(10, 9, 2, "heavy.example.org."),
        ];
        // A pick of 0 falls into the first record's share, any pick from 1 to 9 into the second.
        assert_eq!(
            order(records.clone(), &mut |_| 0),
            vec![
                target("light.example.org", 1),
                target("heavy.example.org", 2)
            ]
        );
        assert_eq!(
            order(records, &mut |_| 5),
            vec![
                target("heavy.example.org", 2),
                target("light.example.org", 1)
            ]
        );
    }

    #[test]
    fn zero_weight_comes_after_weighted_records() {
        let records = vec![
            srv(10, 0, 1, "zero.example.org."),
            srv(10, 5, 2, "weighted.example.org."),
        ];
        assert_eq!(
            order(records, &mut |_| 0),
            vec![
                target("weighted.example.org", 2),
                target("zero.example.org", 1)
            ]
        );
    }

    #[test]
    fn a_root_target_means_no_service() {
        assert!(order(vec![srv(0, 0, 1, ".")], &mut |_| 0).is_empty());
    }

    #[tokio::test]
    async fn a_published_record_gives_its_target() {
        let dns = dns_fixture("srv.test", vec![srv(0, 0, 12345, "voice.srv.test.")]).await;
        assert_eq!(
            lookup(&resolver_for(dns), "srv.test").await,
            vec![target("voice.srv.test", 12345)]
        );
    }

    #[tokio::test]
    async fn no_record_gives_nothing() {
        let dns = dns_fixture("srv.test", Vec::new()).await;
        assert!(lookup(&resolver_for(dns), "srv.test").await.is_empty());
        assert!(lookup(&resolver_for(dns), "other.test").await.is_empty());
    }

    #[tokio::test]
    async fn without_a_record_the_entered_address_is_used() {
        let dns = dns_fixture("srv.test", Vec::new()).await;
        assert_eq!(
            targets_via(Some(&resolver_for(dns)), "srv.test", DEFAULT_PORT).await,
            vec![target("srv.test", DEFAULT_PORT)]
        );
        assert_eq!(
            targets_via(None, "srv.test", DEFAULT_PORT).await,
            vec![target("srv.test", DEFAULT_PORT)]
        );
    }

    /// The phone builds: no system resolver exists, so a host name on the default port is not
    /// looked up at all. The DNS test hook is not set in unit tests.
    #[cfg(not(feature = "system-dns"))]
    #[tokio::test]
    async fn without_a_system_resolver_the_entered_address_is_used() {
        let _alone = HOST_LOOKUP_TESTS.lock().await;
        assert!(source().is_none());
        assert_eq!(
            targets("srv.test", DEFAULT_PORT).await,
            vec![target("srv.test", DEFAULT_PORT)]
        );
    }

    #[tokio::test]
    async fn an_explicit_port_wins_over_a_record() {
        let dns = dns_fixture("srv.test", vec![srv(0, 0, 12345, "voice.srv.test.")]).await;
        let resolver = resolver_for(dns);
        assert_eq!(
            targets_via(Some(&resolver), "srv.test", DEFAULT_PORT).await,
            vec![target("voice.srv.test", 12345)]
        );
        assert_eq!(
            targets_via(Some(&resolver), "srv.test", 4000).await,
            vec![target("srv.test", 4000)]
        );
    }

    #[tokio::test]
    async fn an_unanswered_lookup_falls_back_to_the_entered_address() {
        // A socket that never answers: the lookup gives up and the address is used as entered.
        let silent = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .expect("bind");
        let resolver = resolver_for(silent.local_addr().expect("addr"));
        assert_eq!(
            targets_via(Some(&resolver), "srv.test", DEFAULT_PORT).await,
            vec![target("srv.test", DEFAULT_PORT)]
        );
    }

    #[tokio::test]
    async fn the_applications_lookup_gets_the_srv_name_and_its_records_are_ordered() {
        let (source, asked) = host_source(|| {
            Ok(vec![
                srv(20, 0, 3, "backup.srv.test."),
                srv(10, 0, 1, "zero.srv.test."),
                srv(10, 5, 2, "weighted.srv.test."),
            ])
        });
        assert_eq!(
            targets_via(Some(&source), "srv.test", DEFAULT_PORT).await,
            vec![
                target("weighted.srv.test", 2),
                target("zero.srv.test", 1),
                target("backup.srv.test", 3)
            ]
        );
        assert_eq!(*asked.lock().expect("lock"), ["_mumble._tcp.srv.test."]);
    }

    #[tokio::test]
    async fn the_applications_lookup_is_not_asked_for_addresses_without_records() {
        let (source, asked) = host_source(|| Ok(vec![srv(0, 0, 12345, "voice.srv.test.")]));
        for (host, port) in [
            ("192.0.2.1", DEFAULT_PORT),
            ("[2001:db8::1]", DEFAULT_PORT),
            ("localhost", DEFAULT_PORT),
            ("srv.test", 4000),
        ] {
            assert_eq!(
                targets_via(Some(&source), host, port).await,
                vec![target(host, port)]
            );
        }
        assert!(asked.lock().expect("lock").is_empty());
    }

    #[tokio::test]
    async fn a_failed_or_empty_lookup_of_the_application_falls_back_to_the_entered_address() {
        let (failing, asked) = host_source(|| Err(anyhow::anyhow!("no network")));
        assert_eq!(
            targets_via(Some(&failing), "srv.test", DEFAULT_PORT).await,
            vec![target("srv.test", DEFAULT_PORT)]
        );
        assert_eq!(asked.lock().expect("lock").len(), 1);

        let (empty, asked) = host_source(|| Ok(Vec::new()));
        assert_eq!(
            targets_via(Some(&empty), "srv.test", DEFAULT_PORT).await,
            vec![target("srv.test", DEFAULT_PORT)]
        );
        assert_eq!(asked.lock().expect("lock").len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn a_lookup_of_the_application_that_never_answers_is_given_up_after_the_timeout() {
        let source = Source::Host(boxed(|_| std::future::pending()));
        let started = tokio::time::Instant::now();
        assert_eq!(
            targets_via(Some(&source), "srv.test", DEFAULT_PORT).await,
            vec![target("srv.test", DEFAULT_PORT)]
        );
        assert_eq!(started.elapsed(), LOOKUP_TIMEOUT);
    }

    #[tokio::test]
    async fn the_applications_lookup_is_used_until_it_is_cleared() {
        let _alone = HOST_LOOKUP_TESTS.lock().await;
        // Only this test's name gets an answer: other tests may connect while the lookup is set.
        async fn answer(name: String, port: u16) -> anyhow::Result<Vec<SRV>> {
            Ok(match name.as_str() {
                "_mumble._tcp.hook.test." => vec![srv(0, 0, port, "voice.hook.test.")],
                _ => Vec::new(),
            })
        }
        set_lookup(|name| answer(name, 12345));
        assert_eq!(
            targets("hook.test", DEFAULT_PORT).await,
            vec![target("voice.hook.test", 12345)]
        );
        assert_eq!(
            targets("hook.test", 4000).await,
            vec![target("hook.test", 4000)]
        );

        set_lookup(|name| answer(name, 23456));
        assert_eq!(
            targets("hook.test", DEFAULT_PORT).await,
            vec![target("voice.hook.test", 23456)]
        );

        clear_lookup();
        assert!(!matches!(source(), Some(Source::Host(_))));
        // With the system resolver the name would go to the network's DNS servers from here on.
        #[cfg(not(feature = "system-dns"))]
        assert_eq!(
            targets("hook.test", DEFAULT_PORT).await,
            vec![target("hook.test", DEFAULT_PORT)]
        );
    }

    #[test]
    fn a_raw_answer_gives_its_srv_records() {
        let records = [
            srv(10, 5, 12345, "voice.srv.test."),
            srv(20, 0, 64738, "backup.srv.test."),
        ];
        let mut message = answer_message(&records);
        // A record of another type in the answer (an alias would look the same) is left out.
        message.add_answer(Record::from_rdata(
            Name::from_ascii("voice.srv.test.").expect("name"),
            60,
            RData::A(A::new(192, 0, 2, 1)),
        ));
        let bytes = message.to_bytes().expect("encode");
        assert_eq!(records_in_answer(&bytes).expect("answer"), records);
    }

    #[test]
    fn a_raw_answer_without_records_gives_nothing() {
        let mut message = answer_message(&[]);
        message.metadata.response_code = ResponseCode::NXDomain;
        let bytes = message.to_bytes().expect("encode");
        assert!(records_in_answer(&bytes).expect("answer").is_empty());
    }

    #[test]
    fn a_malformed_raw_answer_is_an_error() {
        let bytes = answer_message(&[srv(10, 5, 12345, "voice.srv.test.")])
            .to_bytes()
            .expect("encode");
        // Cut off anywhere, the message is incomplete.
        for len in 0..bytes.len() {
            assert!(records_in_answer(&bytes[..len]).is_err(), "{len} bytes");
        }
        assert!(records_in_answer(&[0xff; 64]).is_err());
        // A header that promises one answer more than the message carries.
        let mut short = bytes.clone();
        short[7] = 2;
        assert!(records_in_answer(&short).is_err());
        // Whatever one wrong byte turns the message into, reading it must not panic.
        for at in 0..bytes.len() {
            for wrong in [0x00, 0x3f, 0xc0, 0xff] {
                let mut corrupt = bytes.clone();
                corrupt[at] = wrong;
                let _ = records_in_answer(&corrupt);
            }
        }
    }

    /// Priority 10, weight 5, port 12345, target `voice.srv.test.` as record data on the wire.
    const RDATA: &[u8] = b"\x00\x0a\x00\x05\x30\x39\x05voice\x03srv\x04test\x00";

    #[test]
    fn record_data_gives_its_srv_record() {
        assert_eq!(
            record_from_rdata(RDATA).expect("record"),
            srv(10, 5, 12345, "voice.srv.test.")
        );
    }

    #[test]
    fn malformed_record_data_is_an_error() {
        for len in 0..RDATA.len() {
            assert!(record_from_rdata(&RDATA[..len]).is_err(), "{len} bytes");
        }
        let mut too_long = RDATA.to_vec();
        too_long.push(0);
        assert!(record_from_rdata(&too_long).is_err());
        // A target that points at itself instead of ending.
        assert!(record_from_rdata(b"\x00\x0a\x00\x05\x30\x39\xc0\x06").is_err());
        // Whatever one wrong byte turns the data into, reading it must not panic.
        for at in 0..RDATA.len() {
            for wrong in [0x00, 0x3f, 0xc0, 0xff] {
                let mut corrupt = RDATA.to_vec();
                corrupt[at] = wrong;
                let _ = record_from_rdata(&corrupt);
            }
        }
    }
}
