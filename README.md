# socks — Modular SOCKS5 Workspace in Rust

A modular, async SOCKS5 (RFC 1928 & RFC 1929) implementation in Rust built on Tokio, split into reusable protocol, client, server, and CLI crates.

> **Note:** The modular Cargo workspace on this branch was developed with AI assistance. The original hand-written single-crate prototype is preserved on the `legacy` branch.

## Workspace Structure

```text
crates/
├── socks-proto   # Shared SOCKS5 protocol types, async framing, and error definitions
├── socks-client  # Reusable SOCKS5 client library (TCP Connect, TCP Bind, UDP Associate)
├── socks-server  # Reusable SOCKS5 server library with pluggable auth & graceful shutdown
└── socks-cli     # Command-line tool (`socks`) for running the server and client modes
```

## Features

- **SOCKS5 Protocol (RFC 1928)**
  - TCP `CONNECT` (`0x01`)
  - TCP `BIND` (`0x02`)
  - `UDP ASSOCIATE` (`0x03`)
  - IPv4, IPv6, and Domain Name resolution
- **Authentication (RFC 1929)**
  - `NoAuth` (`0x00`)
  - `Username/Password` (`0x02`)
  - Extensible `Authenticator` trait for custom/private methods (`0x80..=0xFE`)
- **Resource & Error Management**
  - Typed `ProtocolError` / `ClientError` / `ServerError` (no panics on malformed packets)
  - Configurable handshake & connect timeouts
  - Graceful server shutdown via `ServerHandle`
  - End-to-end integration tests covering all three modes

## Building & Testing

### Prerequisites

- Rust 1.70+ & Cargo

### Build

```bash
cargo build --workspace --release
```

### Run Tests

```bash
cargo test --workspace
```

## CLI Usage (`socks-cli`)

### 1. Start the SOCKS5 Server

```bash
# Default: 127.0.0.1:1080 (NoAuth)
cargo run -p socks-cli -- server

# Custom host/port with verbose logging
cargo run -p socks-cli -- server --host 0.0.0.0 --port 1080 -v

# With Username/Password authentication
cargo run -p socks-cli -- server --host 127.0.0.1 --port 1080 --username alice --password secret
```

### 2. TCP Connect (`connect` & `curl`)

```bash
# Minimal HTTP GET through the SOCKS5 proxy
cargo run -p socks-cli -- curl --proxy 127.0.0.1:1080 http://example.com/

# Interactive TCP stream (stdin/stdout)
cargo run -p socks-cli -- connect --proxy 127.0.0.1:1080 example.com:80
```

You can also use standard `curl`:

```bash
curl --socks5-hostname 127.0.0.1:1080 https://example.com
```

### 3. UDP Associate (`udp`)

```bash
# Terminal 1: start a local UDP echo target
python3 -c 'import socket; s=socket.socket(socket.AF_INET,socket.SOCK_DGRAM); s.bind(("127.0.0.1",9000)); d,a=s.recvfrom(4096); s.sendto(b"echo: "+d,a)'

# Terminal 2: send a UDP datagram via SOCKS5
cargo run -p socks-cli -- udp --proxy 127.0.0.1:1080 127.0.0.1:9000 "hello udp"
```

### 4. TCP Bind (`bind`)

```bash
# Terminal 1: request the proxy to bind a listening port
cargo run -p socks-cli -- bind --proxy 127.0.0.1:1080
# Output: Proxy listening on 127.0.0.1:<port>

# Terminal 2: connect to the bound port as a remote peer
nc 127.0.0.1 <port>
```

## Library Usage

### `socks-client`

```rust
use socks_client::{Socks5Datagram, Socks5Listener, Socks5Stream, TargetAddr};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

// TCP Connect (implements AsyncRead + AsyncWrite)
let mut stream = Socks5Stream::connect("127.0.0.1:1080", ("example.com", 80)).await?;
stream.write_all(b"GET / HTTP/1.1\r\nHost: example.com\r\n\r\n").await?;

// UDP Associate
let udp = Socks5Datagram::bind("127.0.0.1:1080").await?;
udp.send_to(b"hello", ("127.0.0.1", 9000)).await?;

// TCP Bind
let listener = Socks5Listener::bind("127.0.0.1:1080", TargetAddr::unspecified_v4()).await?;
println!("Waiting for peer on {}", listener.bound_addr());
let (mut inbound, peer) = listener.accept().await?;
```

### `socks-server`

```rust
use socks_server::Socks5Server;

let server = Socks5Server::bind("127.0.0.1:1080").await?;
let handle = server.handle(); // call handle.shutdown() for graceful shutdown
server.serve().await?;
```

## License

MIT — see [LICENSE](LICENSE) for details.
