use crate::executor::DefaultTokioExecutor;
use crate::protocols;
use crate::protocols::dns::DnsResolver;
use crate::restrictions::types;
use crate::restrictions::types::{AllowConfig, MatchConfig, RestrictionConfig, RestrictionsRules};
use crate::somark::SoMark;
use crate::tunnel::client::{WsClient, WsClientConfig};
use crate::tunnel::listeners::{TcpTunnelListener, UdpTunnelListener};
use crate::tunnel::server::{WsServer, WsServerConfig};
use crate::tunnel::transport::{TransportAddr, TransportScheme};
use bytes::BytesMut;
use futures_util::StreamExt;
use hyper::http::HeaderValue;
use ipnet::{IpNet, Ipv4Net, Ipv6Net};
use regex::Regex;
use rstest::{fixture, rstest};
use scopeguard::defer;
use serial_test::serial;
use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::pin;
use url::Host;

#[fixture]
fn dns_resolver() -> DnsResolver {
    DnsResolver::new_from_urls(&[], None, SoMark::new(None), true).expect("Cannot create DNS resolver")
}

#[fixture]
fn server_no_tls(dns_resolver: DnsResolver) -> WsServer {
    let server_config = WsServerConfig {
        socket_so_mark: SoMark::new(None),
        bind: "127.0.0.1:8080".parse().unwrap(),
        websocket_ping_frequency: Some(Duration::from_secs(10)),
        timeout_connect: Duration::from_secs(10),
        websocket_mask_frame: false,
        tls: None,
        dns_resolver,
        restriction_config: None,
        http_proxy: None,
        remote_server_idle_timeout: Duration::from_secs(30),
    };
    WsServer::new(server_config, DefaultTokioExecutor::default())
}

#[fixture]
async fn client_ws(dns_resolver: DnsResolver) -> WsClient {
    let client_config = WsClientConfig {
        remote_addr: TransportAddr::new(TransportScheme::Ws, Host::Ipv4("127.0.0.1".parse().unwrap()), 8080, None)
            .unwrap(),
        socket_so_mark: SoMark::new(None),
        http_upgrade_path_prefix: "wstunnel".to_string(),
        http_upgrade_credentials: None,
        http_headers: HashMap::new(),
        http_headers_file: None,
        http_header_host: HeaderValue::from_static("127.0.0.1:8080"),
        timeout_connect: Duration::from_secs(10),
        websocket_ping_frequency: Some(Duration::from_secs(10)),
        websocket_mask_frame: false,
        dns_resolver,
        http_proxy: None,
    };

    WsClient::new(
        client_config,
        1,
        Duration::from_secs(1),
        Duration::from_secs(1),
        DefaultTokioExecutor::default(),
    )
    .await
    .unwrap()
}

#[fixture]
fn no_restrictions() -> RestrictionsRules {
    pub fn default_host() -> Regex {
        Regex::new("^.*$").unwrap()
    }

    pub fn default_cidr() -> Vec<IpNet> {
        vec![IpNet::V4(Ipv4Net::default()), IpNet::V6(Ipv6Net::default())]
    }

    let tunnels = types::AllowConfig::Tunnel(types::AllowTunnelConfig {
        protocol: vec![],
        port: vec![],
        host: default_host(),
        cidr: default_cidr(),
    });
    let reverse_tunnel = AllowConfig::ReverseTunnel(types::AllowReverseTunnelConfig {
        protocol: vec![],
        port: vec![],
        port_mapping: Default::default(),
        cidr: default_cidr(),
    });

    RestrictionsRules {
        restrictions: vec![RestrictionConfig {
            name: "".to_string(),
            r#match: vec![MatchConfig::Any],
            allow: vec![tunnels, reverse_tunnel],
        }],
    }
}

const TUNNEL_LISTEN: (SocketAddr, Host) = (
    SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(127, 0, 0, 1), 9998)),
    Host::Ipv4(Ipv4Addr::new(127, 0, 0, 1)),
);
const ENDPOINT_LISTEN: (SocketAddr, Host) = (
    SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(127, 0, 0, 1), 9999)),
    Host::Ipv4(Ipv4Addr::new(127, 0, 0, 1)),
);

#[rstest]
#[timeout(Duration::from_secs(10))]
#[tokio::test]
#[serial]
async fn test_tcp_tunnel(
    #[future] client_ws: WsClient,
    server_no_tls: WsServer,
    no_restrictions: RestrictionsRules,
    dns_resolver: DnsResolver,
) {
    let server_h = tokio::spawn(server_no_tls.serve(no_restrictions));
    defer! { server_h.abort(); };

    let client_ws = client_ws.await;

    let server = TcpTunnelListener::new(TUNNEL_LISTEN.0, (ENDPOINT_LISTEN.1, ENDPOINT_LISTEN.0.port()), false)
        .await
        .unwrap();
    tokio::spawn(async move {
        client_ws.run_tunnel(server).await.unwrap();
    });

    let mut tcp_listener = protocols::tcp::run_server(ENDPOINT_LISTEN.0, false).await.unwrap();
    let mut client = protocols::tcp::connect(
        &TUNNEL_LISTEN.1,
        TUNNEL_LISTEN.0.port(),
        SoMark::new(None),
        Duration::from_secs(10),
        &dns_resolver,
    )
    .await
    .unwrap();

    client.write_all(b"Hello").await.unwrap();
    let mut dd = tcp_listener.next().await.unwrap().unwrap();
    let mut buf = BytesMut::new();
    dd.read_buf(&mut buf).await.unwrap();
    assert_eq!(&buf[..5], b"Hello");
    buf.clear();

    dd.write_all(b"world!").await.unwrap();
    client.read_buf(&mut buf).await.unwrap();
    assert_eq!(&buf[..6], b"world!");
}

#[rstest]
#[timeout(Duration::from_secs(10))]
#[tokio::test]
#[serial]
async fn test_udp_tunnel(
    #[future] client_ws: WsClient,
    server_no_tls: WsServer,
    no_restrictions: RestrictionsRules,
    dns_resolver: DnsResolver,
) {
    let server_h = tokio::spawn(server_no_tls.serve(no_restrictions));
    defer! { server_h.abort(); };

    let client_ws = client_ws.await;

    let server = UdpTunnelListener::new(TUNNEL_LISTEN.0, (ENDPOINT_LISTEN.1, ENDPOINT_LISTEN.0.port()), None)
        .await
        .unwrap();
    tokio::spawn(async move {
        client_ws.run_tunnel(server).await.unwrap();
    });

    let udp_listener = protocols::udp::run_server(ENDPOINT_LISTEN.0, None, |_| Ok(()), |s| Ok(s.clone()))
        .await
        .unwrap();
    let mut client = protocols::udp::connect(
        &TUNNEL_LISTEN.1,
        TUNNEL_LISTEN.0.port(),
        Duration::from_secs(10),
        SoMark::new(None),
        &dns_resolver,
    )
    .await
    .unwrap();

    client.write_all(b"Hello").await.unwrap();
    pin!(udp_listener);
    let dd = udp_listener.next().await.unwrap().unwrap();
    pin!(dd);
    let mut buf = BytesMut::new();
    dd.read_buf(&mut buf).await.unwrap();
    assert_eq!(&buf[..5], b"Hello");
    buf.clear();

    dd.writer().write_all(b"world!").await.unwrap();
    client.read_buf(&mut buf).await.unwrap();
    assert_eq!(&buf[..6], b"world!");
}

// ///////////////////////////////
// FFI shutdown
// ///////////////////////////////

#[derive(Debug)]
enum ProxyEvent {
    Accepted,
    ClientClosed,
}

/// Bind to port 0 and hand the port back, so tests that must name a port in
/// an argument string don't collide with each other.
fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

async fn run_udp_echo(socket: tokio::net::UdpSocket) {
    let mut buf = [0u8; 1500];
    while let Ok((n, peer)) = socket.recv_from(&mut buf).await {
        let _ = socket.send_to(&buf[..n], peer).await;
    }
}

/// TCP pass-through in front of the wstunnel server. It reports each
/// connection it relays and the moment the wstunnel client closes it, which
/// the server itself does not expose.
async fn run_reporting_proxy(
    listener: tokio::net::TcpListener,
    upstream: SocketAddr,
    events: tokio::sync::mpsc::UnboundedSender<ProxyEvent>,
) {
    while let Ok((client, _)) = listener.accept().await {
        let events = events.clone();
        tokio::spawn(async move {
            let Ok(server) = tokio::net::TcpStream::connect(upstream).await else {
                return;
            };
            let _ = events.send(ProxyEvent::Accepted);
            let (mut client_rx, mut client_tx) = client.into_split();
            let (mut server_rx, mut server_tx) = server.into_split();
            tokio::spawn(async move {
                let _ = tokio::io::copy(&mut server_rx, &mut client_tx).await;
            });
            let _ = tokio::io::copy(&mut client_rx, &mut server_tx).await;
            let _ = events.send(ProxyEvent::ClientClosed);
        });
    }
}

/// Start a wstunnel server, a UDP echo target and the reporting proxy.
/// Returns the proxy port and the echo port.
async fn start_server_behind_proxy(events: tokio::sync::mpsc::UnboundedSender<ProxyEvent>) -> (u16, u16) {
    let server_addr = SocketAddr::from((Ipv4Addr::LOCALHOST, free_port()));
    let server_config = WsServerConfig {
        socket_so_mark: SoMark::new(None),
        bind: server_addr,
        websocket_ping_frequency: Some(Duration::from_secs(10)),
        timeout_connect: Duration::from_secs(10),
        websocket_mask_frame: false,
        tls: None,
        dns_resolver: dns_resolver(),
        restriction_config: None,
        http_proxy: None,
        remote_server_idle_timeout: Duration::from_secs(30),
    };
    let server = WsServer::new(server_config, DefaultTokioExecutor::default());
    tokio::spawn(server.serve(no_restrictions()));
    while tokio::net::TcpStream::connect(server_addr).await.is_err() {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let echo = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let echo_port = echo.local_addr().unwrap().port();
    tokio::spawn(run_udp_echo(echo));

    let proxy = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy_port = proxy.local_addr().unwrap().port();
    tokio::spawn(run_reporting_proxy(proxy, server_addr, events));

    (proxy_port, echo_port)
}

async fn udp_round_trip(tunnel: SocketAddr) -> bool {
    let socket = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    socket.connect(tunnel).await.unwrap();
    let mut buf = [0u8; 64];
    for _ in 0..20 {
        let _ = socket.send(b"ping").await;
        if let Ok(Ok(n)) = tokio::time::timeout(Duration::from_millis(500), socket.recv(&mut buf)).await {
            if &buf[..n] == b"ping" {
                return true;
            }
        }
    }
    false
}

/// Drain whatever the proxy has reported so far into the two counters.
fn drain_proxy_events(
    events: &mut tokio::sync::mpsc::UnboundedReceiver<ProxyEvent>,
    accepted: &mut usize,
    closed: &mut usize,
) {
    while let Ok(event) = events.try_recv() {
        match event {
            ProxyEvent::Accepted => *accepted += 1,
            ProxyEvent::ClientClosed => *closed += 1,
        }
    }
}

/// `wstunnel_shutdown` has to take down everything its instance started: the
/// websocket connection to the server and the local UDP listener. Both live in
/// tasks spawned off the instance's main future, and the runtime is shared by
/// every instance, so ending that future alone leaves them running for the
/// rest of the process (seen in the app as a stale connection on the previous
/// network interface after every network change).
#[test]
fn test_ffi_shutdown_closes_tunnel() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (events_tx, mut events) = tokio::sync::mpsc::unbounded_channel();
    let (proxy_port, echo_port) = rt.block_on(start_server_behind_proxy(events_tx));

    // Same shape as ObfuscationConfig.Wstunnel.generateRunCmd() in the app.
    let tunnel_port = free_port();
    let args = std::ffi::CString::new(format!(
        "wstunnel client -L udp://127.0.0.1:{tunnel_port}:127.0.0.1:{echo_port}?timeout_sec=0 ws://127.0.0.1:{proxy_port}"
    ))
    .unwrap();
    let handle = unsafe { crate::wstunnel_run(args.as_ptr()) };
    assert_ne!(handle, 0, "wstunnel_run failed");

    let tunnel_addr = SocketAddr::from((Ipv4Addr::LOCALHOST, tunnel_port));
    assert!(rt.block_on(udp_round_trip(tunnel_addr)), "no echo through the tunnel");
    let (mut accepted, mut closed) = (0, 0);
    drain_proxy_events(&mut events, &mut accepted, &mut closed);
    assert!(accepted > closed, "the round trip left no open websocket connection");

    // Called outside any runtime, like the app calls it.
    unsafe { crate::wstunnel_shutdown(handle) };

    rt.block_on(async {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while closed < accepted && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(50)).await;
            drain_proxy_events(&mut events, &mut accepted, &mut closed);
        }
    });
    assert_eq!(
        closed,
        accepted,
        "{} websocket connection(s) still open after wstunnel_shutdown",
        accepted - closed
    );

    // A live listener would open a fresh websocket connection for a new sender.
    let accepted_before = accepted;
    rt.block_on(async {
        let socket = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let _ = socket.send_to(b"ping", tunnel_addr).await;
        tokio::time::sleep(Duration::from_secs(1)).await;
    });
    drain_proxy_events(&mut events, &mut accepted, &mut closed);
    assert_eq!(
        accepted, accepted_before,
        "the UDP listener still accepts after wstunnel_shutdown"
    );
}

//#[rstest]
//#[timeout(Duration::from_secs(10))]
//#[tokio::test]
//async fn test_socks5_tunnel(
//    #[future] client_ws: WsClient,
//    server_no_tls: WsServer,
//    no_restrictions: RestrictionsRules,
//    dns_resolver: DnsResolver,
//) {
//    let server_h = tokio::spawn(server_no_tls.serve(no_restrictions));
//    defer! { server_h.abort(); };
//
//    let client_ws = client_ws.await;
//
//    let server = Socks5TunnelListener::new(TUNNEL_LISTEN.0, None, None).await.unwrap();
//    tokio::spawn(async move { client_ws.run_tunnel(server).await.unwrap(); });
//
//    let socks5_listener = protocols::socks5::run_server(ENDPOINT_LISTEN.0, None, None).await.unwrap();
//    let mut client = protocols::tcp::connect(&TUNNEL_LISTEN.1, TUNNEL_LISTEN.0.port(), None, Duration::from_secs(10), &dns_resolver).await.unwrap();
//
//    client.write_all(b"Hello").await.unwrap();
//    pin!(socks5_listener);
//    let (dd, _) = socks5_listener.next().await.unwrap().unwrap();
//    let (mut read, mut write) = dd.into_split();
//    let mut buf = BytesMut::new();
//    read.read_buf(&mut buf).await.unwrap();
//    assert_eq!(&buf[..5], b"Hello");
//    buf.clear();
//
//    write.write_all(b"world!").await.unwrap();
//    client.read_buf(&mut buf).await.unwrap();
//    assert_eq!(&buf[..6], b"world!");
//}
