//! Just enough IP parsing to identify a flow.
//!
//! Only the fields needed for process attribution are read: addresses,
//! protocol and ports. Fragments after the first one carry no transport
//! header and are reported as unparseable, which makes the engine forward them
//! untouched.
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PacketInfo {
    pub protocol: u8,
    pub source: IpAddr,
    pub destination: IpAddr,
    pub source_port: u16,
    pub destination_port: u16,
}

impl PacketInfo {
    pub fn touches_loopback(&self) -> bool {
        self.source.is_loopback() || self.destination.is_loopback()
    }
}

pub fn parse(bytes: &[u8]) -> Option<PacketInfo> {
    match bytes.first()? >> 4 {
        4 => parse_ipv4(bytes),
        6 => parse_ipv6(bytes),
        _ => None,
    }
}

fn parse_ipv4(bytes: &[u8]) -> Option<PacketInfo> {
    if bytes.len() < 20 {
        return None;
    }
    let header_length = usize::from(bytes[0] & 0x0F) * 4;
    if header_length < 20 || bytes.len() < header_length {
        return None;
    }
    let total_length = usize::from(u16::from_be_bytes([bytes[2], bytes[3]]));
    let end = total_length.clamp(header_length, bytes.len());
    let flags_and_offset = u16::from_be_bytes([bytes[6], bytes[7]]);
    // A non-zero fragment offset means the transport header is not here.
    if flags_and_offset & 0x1FFF != 0 {
        return None;
    }
    let protocol = bytes[9];
    let (source_port, destination_port) = ports(protocol, &bytes[header_length..end])?;
    Some(PacketInfo {
        protocol,
        source: IpAddr::V4(Ipv4Addr::new(bytes[12], bytes[13], bytes[14], bytes[15])),
        destination: IpAddr::V4(Ipv4Addr::new(bytes[16], bytes[17], bytes[18], bytes[19])),
        source_port,
        destination_port,
    })
}

fn parse_ipv6(bytes: &[u8]) -> Option<PacketInfo> {
    if bytes.len() < 40 {
        return None;
    }
    let protocol = bytes[6];
    let (source_port, destination_port) = ports(protocol, &bytes[40..])?;
    let mut source = [0u8; 16];
    source.copy_from_slice(&bytes[8..24]);
    let mut destination = [0u8; 16];
    destination.copy_from_slice(&bytes[24..40]);
    Some(PacketInfo {
        protocol,
        source: IpAddr::V6(Ipv6Addr::from(source)),
        destination: IpAddr::V6(Ipv6Addr::from(destination)),
        source_port,
        destination_port,
    })
}

fn ports(protocol: u8, transport: &[u8]) -> Option<(u16, u16)> {
    match protocol {
        6 | 17 if transport.len() >= 4 => Some((
            u16::from_be_bytes([transport[0], transport[1]]),
            u16::from_be_bytes([transport[2], transport[3]]),
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ipv4_tcp(source: [u8; 4], destination: [u8; 4], ports: (u16, u16)) -> Vec<u8> {
        let mut bytes = vec![0u8; 20 + 20];
        bytes[0] = 0x45;
        let total = bytes.len() as u16;
        bytes[2..4].copy_from_slice(&total.to_be_bytes());
        bytes[9] = 6;
        bytes[12..16].copy_from_slice(&source);
        bytes[16..20].copy_from_slice(&destination);
        bytes[20..22].copy_from_slice(&ports.0.to_be_bytes());
        bytes[22..24].copy_from_slice(&ports.1.to_be_bytes());
        bytes
    }

    #[test]
    fn parses_ipv4_tcp() {
        let packet = ipv4_tcp([192, 168, 1, 5], [93, 184, 216, 34], (52000, 443));
        let info = parse(&packet).expect("must parse");
        assert_eq!(info.protocol, 6);
        assert_eq!(info.source.to_string(), "192.168.1.5");
        assert_eq!(info.destination.to_string(), "93.184.216.34");
        assert_eq!((info.source_port, info.destination_port), (52000, 443));
        assert!(!info.touches_loopback());
    }

    #[test]
    fn parses_ipv4_udp() {
        let mut packet = ipv4_tcp([10, 0, 0, 1], [10, 0, 0, 2], (40000, 3478));
        packet[9] = 17;
        let info = parse(&packet).expect("must parse");
        assert_eq!(info.protocol, 17);
        assert_eq!(info.destination_port, 3478);
    }

    #[test]
    fn ignores_non_first_fragments() {
        let mut packet = ipv4_tcp([10, 0, 0, 1], [10, 0, 0, 2], (1, 2));
        packet[6] = 0x00;
        packet[7] = 0x10; // fragment offset 16
        assert!(parse(&packet).is_none());
    }

    #[test]
    fn ignores_icmp_and_truncated_packets() {
        let mut packet = ipv4_tcp([10, 0, 0, 1], [10, 0, 0, 2], (1, 2));
        packet[9] = 1;
        assert!(parse(&packet).is_none());
        assert!(parse(&packet[..10]).is_none());
        assert!(parse(&[]).is_none());
    }

    #[test]
    fn parses_ipv6_tcp() {
        let mut bytes = vec![0u8; 40 + 20];
        bytes[0] = 0x60;
        bytes[6] = 6;
        bytes[8..24].copy_from_slice(&[0x20, 0x01, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
        bytes[24..40]
            .copy_from_slice(&[0x20, 0x01, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2]);
        bytes[40..42].copy_from_slice(&443u16.to_be_bytes());
        bytes[42..44].copy_from_slice(&80u16.to_be_bytes());
        let info = parse(&bytes).expect("must parse");
        assert_eq!(info.protocol, 6);
        assert_eq!(info.source_port, 443);
        assert_eq!(info.destination_port, 80);
    }

    #[test]
    fn detects_loopback() {
        let packet = ipv4_tcp([127, 0, 0, 1], [127, 0, 0, 1], (1000, 2000));
        assert!(parse(&packet).unwrap().touches_loopback());
    }
}
