use socks_client::{ClientConfig, Socks5Datagram, Socks5Listener, Socks5Stream, TargetAddr};
use socks_server::{ServerConfig, Socks5Server, UserPassAuth};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};

#[tokio::test]
async fn tcp_connect_echo() {
    // 1. Start local TCP echo target
    let echo_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let echo_addr = echo_listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (mut sock, _) = echo_listener.accept().await.unwrap();
        let mut buf = [0u8; 64];
        let n = sock.read(&mut buf).await.unwrap();
        sock.write_all(&buf[..n]).await.unwrap();
    });

    // 2. Start SOCKS5 server
    let server = Socks5Server::bind("127.0.0.1:0").await.unwrap();
    let proxy_addr = server.local_addr().unwrap();
    let handle = server.handle();
    tokio::spawn(async move {
        let _ = server.serve().await;
    });

    // 3. Connect via Socks5Stream
    let mut stream = Socks5Stream::connect(proxy_addr, echo_addr).await.unwrap();
    stream.write_all(b"hello socks5").await.unwrap();
    let mut resp = [0u8; 64];
    let n = stream.read(&mut resp).await.unwrap();
    assert_eq!(&resp[..n], b"hello socks5");

    handle.shutdown();
}

#[tokio::test]
async fn tcp_connect_with_userpass_auth() {
    let echo_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let echo_addr = echo_listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (mut sock, _) = echo_listener.accept().await.unwrap();
        let mut buf = [0u8; 64];
        let n = sock.read(&mut buf).await.unwrap();
        sock.write_all(&buf[..n]).await.unwrap();
    });

    let server = Socks5Server::bind_with_auth(
        "127.0.0.1:0",
        UserPassAuth::new("alice", "secret"),
        ServerConfig::default(),
    )
    .await
    .unwrap();
    let proxy_addr = server.local_addr().unwrap();
    let handle = server.handle();
    tokio::spawn(async move {
        let _ = server.serve().await;
    });

    // Wrong password should fail
    let bad_cfg = ClientConfig::new().with_password("alice", "wrong");
    assert!(Socks5Stream::connect_with_config(proxy_addr, echo_addr, &bad_cfg)
        .await
        .is_err());

    // Correct password should succeed
    let good_cfg = ClientConfig::new().with_password("alice", "secret");
    let mut stream = Socks5Stream::connect_with_config(proxy_addr, echo_addr, &good_cfg)
        .await
        .unwrap();
    stream.write_all(b"authed!").await.unwrap();
    let mut resp = [0u8; 64];
    let n = stream.read(&mut resp).await.unwrap();
    assert_eq!(&resp[..n], b"authed!");

    handle.shutdown();
}

#[tokio::test]
async fn tcp_bind_accepts_remote_peer() {
    let server = Socks5Server::bind("127.0.0.1:0").await.unwrap();
    let proxy_addr = server.local_addr().unwrap();
    let handle = server.handle();
    tokio::spawn(async move {
        let _ = server.serve().await;
    });

    // Client requests TCP BIND
    let listener = Socks5Listener::bind(proxy_addr, TargetAddr::unspecified_v4())
        .await
        .unwrap();
    let bound_addr = listener.bound_addr().resolve().await.unwrap();

    // Remote peer connects to the proxy's bound port
    let remote_task = tokio::spawn(async move {
        let mut remote = TcpStream::connect(bound_addr).await.unwrap();
        remote.write_all(b"from-remote").await.unwrap();
        let mut buf = [0u8; 64];
        let n = remote.read(&mut buf).await.unwrap();
        assert_eq!(&buf[..n], b"from-client");
    });

    let (mut stream, _peer) = listener.accept().await.unwrap();
    let mut buf = [0u8; 64];
    let n = stream.read(&mut buf).await.unwrap();
    assert_eq!(&buf[..n], b"from-remote");
    stream.write_all(b"from-client").await.unwrap();

    remote_task.await.unwrap();
    handle.shutdown();
}

#[tokio::test]
async fn udp_associate_echo() {
    // 1. Start local UDP echo target
    let udp_echo = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let echo_addr = udp_echo.local_addr().unwrap();
    tokio::spawn(async move {
        let mut buf = [0u8; 1024];
        let (n, src) = udp_echo.recv_from(&mut buf).await.unwrap();
        udp_echo.send_to(&buf[..n], src).await.unwrap();
    });

    // 2. Start SOCKS5 server
    let server = Socks5Server::bind("127.0.0.1:0").await.unwrap();
    let proxy_addr = server.local_addr().unwrap();
    let handle = server.handle();
    tokio::spawn(async move {
        let _ = server.serve().await;
    });

    // 3. Send & receive UDP through Socks5Datagram
    let datagram = Socks5Datagram::bind(proxy_addr).await.unwrap();
    datagram.send_to(b"hello udp relay", echo_addr).await.unwrap();

    let mut resp = [0u8; 1024];
    let (n, src) = datagram.recv_from(&mut resp).await.unwrap();
    assert_eq!(&resp[..n], b"hello udp relay");
    assert_eq!(src, TargetAddr::Ip(echo_addr));

    handle.shutdown();
}
