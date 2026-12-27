use crate::address::TargetAddr;
use crate::error::{ProtocolError, Result};

/// SOCKS5 UDP Associate datagram header (RFC 1928 Section 7).
///
/// ```text
/// +----+------+------+----------+----------+----------+
/// |RSV | FRAG | ATYP | DST.ADDR | DST.PORT |   DATA   |
/// +----+------+------+----------+----------+----------+
/// | 2  |  1   |  1   | Variable |    2     | Variable |
/// +----+------+------+----------+----------+----------+
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UdpHeader {
    pub frag: u8,
    pub target: TargetAddr,
}

impl UdpHeader {
    pub fn new(target: TargetAddr) -> Self {
        Self { frag: 0, target }
    }

    /// Encode header + payload into a single UDP datagram buffer.
    pub fn encode_datagram(&self, payload: &[u8]) -> Result<Vec<u8>> {
        let addr_bytes = self.target.to_bytes()?;
        let mut buf = Vec::with_capacity(3 + addr_bytes.len() + payload.len());
        buf.push(0x00);
        buf.push(0x00);
        buf.push(self.frag);
        buf.extend_from_slice(&addr_bytes);
        buf.extend_from_slice(payload);
        Ok(buf)
    }

    /// Decode a UDP datagram, returning `(UdpHeader, payload_slice)`.
    pub fn decode_datagram(bytes: &[u8]) -> Result<(Self, &[u8])> {
        if bytes.len() < 4 {
            return Err(ProtocolError::InvalidPacket("UDP datagram too short"));
        }
        let frag = bytes[2];
        if frag != 0 {
            return Err(ProtocolError::FragmentationNotSupported(frag));
        }
        let (target, consumed) = TargetAddr::from_bytes(&bytes[3..])?;
        let payload = &bytes[3 + consumed..];
        Ok((Self { frag, target }, payload))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};

    #[test]
    fn udp_datagram_roundtrip_ipv4() {
        let addr = TargetAddr::Ip(SocketAddr::V4(SocketAddrV4::new(
            Ipv4Addr::new(127, 0, 0, 1),
            8080,
        )));
        let header = UdpHeader::new(addr.clone());
        let encoded = header.encode_datagram(b"hello udp").unwrap();
        let (decoded, payload) = UdpHeader::decode_datagram(&encoded).unwrap();
        assert_eq!(decoded.frag, 0);
        assert_eq!(decoded.target, addr);
        assert_eq!(payload, b"hello udp");
    }

    #[test]
    fn udp_datagram_roundtrip_domain() {
        let addr = TargetAddr::Domain("example.com".into(), 53);
        let header = UdpHeader::new(addr.clone());
        let encoded = header.encode_datagram(b"dns-query").unwrap();
        let (decoded, payload) = UdpHeader::decode_datagram(&encoded).unwrap();
        assert_eq!(decoded.target, addr);
        assert_eq!(payload, b"dns-query");
    }
}
