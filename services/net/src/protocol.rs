// NOVA_OS - services/net/src/protocol.rs
// Microkernel Network Protocols (Ethernet, ARP, IPv4, ICMP, UDP, DNS, TCP)

#![allow(dead_code)]

pub const ETHERTYPE_ARP: u16 = 0x0806;
pub const ETHERTYPE_IPV4: u16 = 0x0800;
pub const IP_PROTO_ICMP: u8 = 1;
pub const IP_PROTO_TCP: u8 = 6;
pub const IP_PROTO_UDP: u8 = 17;
pub const ICMP_ECHO_REQUEST: u8 = 8;
pub const ICMP_ECHO_REPLY: u8 = 0;

#[repr(C, packed)]
#[derive(Copy, Clone, Debug)]
pub struct EthernetHeader {
    pub dst_mac: [u8; 6],
    pub src_mac: [u8; 6],
    pub ethertype: u16,
}

#[repr(C, packed)]
#[derive(Copy, Clone, Debug)]
pub struct ArpPacket {
    pub hw_type: u16,
    pub proto_type: u16,
    pub hw_len: u8,
    pub proto_len: u8,
    pub opcode: u16,
    pub sender_mac: [u8; 6],
    pub sender_ip: [u8; 4],
    pub target_mac: [u8; 6],
    pub target_ip: [u8; 4],
}

#[repr(C, packed)]
#[derive(Copy, Clone, Debug)]
pub struct Ipv4Header {
    pub ver_ihl: u8,
    pub tos: u8,
    pub total_len: u16,
    pub id: u16,
    pub flags_fragment: u16,
    pub ttl: u8,
    pub protocol: u8,
    pub checksum: u16,
    pub src_ip: [u8; 4],
    pub dst_ip: [u8; 4],
}

#[repr(C, packed)]
#[derive(Copy, Clone, Debug)]
pub struct IcmpHeader {
    pub icmp_type: u8,
    pub code: u8,
    pub checksum: u16,
    pub id: u16,
    pub seq: u16,
}

#[repr(C, packed)]
#[derive(Copy, Clone, Debug)]
pub struct UdpHeader {
    pub src_port: u16,
    pub dst_port: u16,
    pub length: u16,
    pub checksum: u16,
}

#[repr(C, packed)]
#[derive(Copy, Clone, Debug)]
pub struct TcpHeader {
    pub src_port: u16,
    pub dst_port: u16,
    pub seq: u32,
    pub ack: u32,
    pub data_offset: u8,
    pub flags: u8,
    pub window: u16,
    pub checksum: u16,
    pub urgent_ptr: u16,
}

pub struct PacketBuilder;

impl PacketBuilder {
    pub fn checksum16(data: &[u8]) -> u16 {
        let mut sum: u32 = 0;
        let mut i = 0;
        while i + 1 < data.len() {
            sum += u16::from_be_bytes([data[i], data[i + 1]]) as u32;
            i += 2;
        }
        if i < data.len() {
            sum += (data[i] as u32) << 8;
        }
        while (sum >> 16) != 0 {
            sum = (sum & 0xFFFF) + (sum >> 16);
        }
        !(sum as u16)
    }

    pub fn build_arp_reply(
        our_mac: [u8; 6],
        our_ip: [u8; 4],
        target_mac: [u8; 6],
        target_ip: [u8; 4],
        out_buf: &mut [u8; 42],
    ) {
        out_buf[0..6].copy_from_slice(&target_mac);
        out_buf[6..12].copy_from_slice(&our_mac);
        out_buf[12] = 0x08;
        out_buf[13] = 0x06;
        out_buf[14] = 0x00; out_buf[15] = 0x01;
        out_buf[16] = 0x08; out_buf[17] = 0x00;
        out_buf[18] = 0x06;
        out_buf[19] = 0x04;
        out_buf[20] = 0x00; out_buf[21] = 0x02;
        out_buf[22..28].copy_from_slice(&our_mac);
        out_buf[28..32].copy_from_slice(&our_ip);
        out_buf[32..38].copy_from_slice(&target_mac);
        out_buf[38..42].copy_from_slice(&target_ip);
    }

    pub fn build_icmp_echo(
        our_mac: [u8; 6],
        dst_mac: [u8; 6],
        src_ip: [u8; 4],
        dst_ip: [u8; 4],
        seq: u16,
        out_buf: &mut [u8; 46],
    ) {
        out_buf[0..6].copy_from_slice(&dst_mac);
        out_buf[6..12].copy_from_slice(&our_mac);
        out_buf[12..14].copy_from_slice(&ETHERTYPE_IPV4.to_be_bytes());
        out_buf[14] = 0x45;
        out_buf[16..18].copy_from_slice(&32u16.to_be_bytes());
        out_buf[22] = 64;
        out_buf[23] = IP_PROTO_ICMP;
        out_buf[26..30].copy_from_slice(&src_ip);
        out_buf[30..34].copy_from_slice(&dst_ip);
        let ip_csum = Self::checksum16(&out_buf[14..34]);
        out_buf[24..26].copy_from_slice(&ip_csum.to_be_bytes());

        out_buf[34] = ICMP_ECHO_REQUEST;
        out_buf[38..40].copy_from_slice(&0x4E56u16.to_be_bytes());
        out_buf[40..42].copy_from_slice(&seq.to_be_bytes());
        out_buf[42..46].copy_from_slice(b"NOVA");
        let icmp_csum = Self::checksum16(&out_buf[34..46]);
        out_buf[36..38].copy_from_slice(&icmp_csum.to_be_bytes());
    }
}
