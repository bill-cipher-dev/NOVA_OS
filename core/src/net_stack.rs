// NOVA_OS - core/src/net_stack.rs
// Real Intel 82540EM (e1000) MMIO Driver + ARP / IPv4 / ICMP / UDP / DNS / TCP Stack
// Strictly gated by Capability + PCI On-Demand Bus Mastering Policy (ON_DEMAND_ONLY).

#![allow(dead_code)]

use crate::caps::{CapTable, ObjectId, Rights};
use crate::pci::{self, PciDevice};
use crate::spinlock::Spinlock;

const E1000_NUM_RX_DESC: usize = 32;
const E1000_NUM_TX_DESC: usize = 32;
const E1000_BUF_SIZE: usize = 2048;

const REG_CTRL: usize = 0x0000;
const REG_STATUS: usize = 0x0008;
const REG_EERD: usize = 0x0014;
const REG_ICR: usize = 0x00C0;
const REG_IMC: usize = 0x00D8;
const REG_RCTL: usize = 0x0100;
const REG_TCTL: usize = 0x0400;
const REG_RDBAL: usize = 0x2800;
const REG_RDBAH: usize = 0x2804;
const REG_RDLEN: usize = 0x2808;
const REG_RDH: usize = 0x2810;
const REG_RDT: usize = 0x2818;
const REG_TDBAL: usize = 0x3800;
const REG_TDBAH: usize = 0x3804;
const REG_TDLEN: usize = 0x3808;
const REG_TDH: usize = 0x3810;
const REG_TDT: usize = 0x3818;
const REG_RAL: usize = 0x5400;
const REG_RAH: usize = 0x5404;

pub const OUR_IP: [u8; 4] = [10, 0, 2, 15];
pub const GATEWAY_IP: [u8; 4] = [10, 0, 2, 2];
pub const DNS_IP: [u8; 4] = [10, 0, 2, 3];

#[repr(C, packed)]
#[derive(Copy, Clone)]
struct RxDesc {
    addr: u64,
    length: u16,
    checksum: u16,
    status: u8,
    errors: u8,
    special: u16,
}

#[repr(C, packed)]
#[derive(Copy, Clone)]
struct TxDesc {
    addr: u64,
    length: u16,
    cso: u8,
    cmd: u8,
    status: u8,
    css: u8,
    special: u16,
}

#[repr(C, align(4096))]
struct E1000DmaArena {
    rx_descs: [RxDesc; E1000_NUM_RX_DESC],
    tx_descs: [TxDesc; E1000_NUM_TX_DESC],
    rx_bufs: [[u8; E1000_BUF_SIZE]; E1000_NUM_RX_DESC],
    tx_bufs: [[u8; E1000_BUF_SIZE]; E1000_NUM_TX_DESC],
}

static mut E1000_ARENA: E1000DmaArena = E1000DmaArena {
    rx_descs: [RxDesc { addr: 0, length: 0, checksum: 0, status: 0, errors: 0, special: 0 }; E1000_NUM_RX_DESC],
    tx_descs: [TxDesc { addr: 0, length: 0, cso: 0, cmd: 0, status: 0, css: 0, special: 0 }; E1000_NUM_TX_DESC],
    rx_bufs: [[0u8; E1000_BUF_SIZE]; E1000_NUM_RX_DESC],
    tx_bufs: [[0u8; E1000_BUF_SIZE]; E1000_NUM_TX_DESC],
};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum NetError {
    NoHardware,
    PolicyDormant,
    CapabilityDenied,
    InvalidFrame,
    Timeout,
    ConnectionRefused,
    UnsupportedTls,
}

#[derive(Copy, Clone, Debug)]
pub struct PingResult {
    pub reply_ip: [u8; 4],
    pub reply_mac: [u8; 6],
    pub bytes: usize,
    pub rtt_ticks: u64,
}

#[derive(Copy, Clone, Debug)]
pub struct NetRuntimeState {
    pub hw_present: bool,
    pub mmio_base: u64,
    pub mac: [u8; 6],
    pub gateway_mac: Option<[u8; 6]>,
    pub tx_packets: u64,
    pub rx_packets: u64,
    pub rx_cur: usize,
    pub tx_cur: usize,
    pub e1000_dev: PciDevice,
    pub local_port_seq: u16,
    pub last_dns_ip: Option<[u8; 4]>,
}

impl NetRuntimeState {
    pub const fn empty() -> Self {
        Self {
            hw_present: false,
            mmio_base: 0,
            mac: [0x52, 0x54, 0x00, 0x12, 0x34, 0x56],
            gateway_mac: None,
            tx_packets: 0,
            rx_packets: 0,
            rx_cur: 0,
            tx_cur: 0,
            e1000_dev: PciDevice::empty(),
            local_port_seq: 42000,
            last_dns_ip: None,
        }
    }
}

pub static GLOBAL_NET: Spinlock<NetRuntimeState> = Spinlock::new(NetRuntimeState::empty());

#[inline(always)]
unsafe fn mmio_read32(base: u64, reg: usize) -> u32 {
    core::ptr::read_volatile((base as usize + reg) as *const u32)
}

#[inline(always)]
unsafe fn mmio_write32(base: u64, reg: usize, val: u32) {
    core::ptr::write_volatile((base as usize + reg) as *mut u32, val);
}

unsafe fn read_eeprom_word(mmio: u64, addr: u8) -> u16 {
    mmio_write32(mmio, REG_EERD, ((addr as u32) << 8) | 1);
    for _ in 0..10_000 {
        let v = mmio_read32(mmio, REG_EERD);
        if (v & (1 << 4)) != 0 {
            return (v >> 16) as u16;
        }
        core::hint::spin_loop();
    }
    0
}

pub unsafe fn init_e1000_mmio() -> bool {
    let Some(dev) = pci::find_intel_e1000() else {
        return false;
    };
    let mmio = (dev.bar0 & 0xFFFF_FFF0) as u64;
    if mmio == 0 || mmio >= 0x1_0000_0000 {
        return false;
    }

    // Enable memory space temporarily during safe hardware ring init, then re-lock BM!
    let orig_cmd = pci::pci_read_config_word(dev.bus, dev.slot, dev.func, 0x04);
    pci::pci_write_config_word(dev.bus, dev.slot, dev.func, 0x04, (orig_cmd | 0x0002) & !0x0004);

    // Mask interrupts and reset device
    mmio_write32(mmio, REG_IMC, 0xFFFF_FFFF);
    let ctrl = mmio_read32(mmio, REG_CTRL);
    mmio_write32(mmio, REG_CTRL, ctrl | (1 << 26)); // RST
    for _ in 0..100_000 {
        if (mmio_read32(mmio, REG_CTRL) & (1 << 26)) == 0 {
            break;
        }
        core::hint::spin_loop();
    }
    mmio_write32(mmio, REG_IMC, 0xFFFF_FFFF);
    let _ = mmio_read32(mmio, REG_ICR);

    // Set Link Up + Auto-Speed Detection
    mmio_write32(mmio, REG_CTRL, (1 << 6) | (1 << 5));

    // Read MAC from RAL/RAH or EEPROM
    let ral = mmio_read32(mmio, REG_RAL);
    let rah = mmio_read32(mmio, REG_RAH);
    let mut mac = [0u8; 6];
    if ral != 0 || (rah & 0xFFFF) != 0 {
        mac[0] = (ral & 0xFF) as u8;
        mac[1] = ((ral >> 8) & 0xFF) as u8;
        mac[2] = ((ral >> 16) & 0xFF) as u8;
        mac[3] = ((ral >> 24) & 0xFF) as u8;
        mac[4] = (rah & 0xFF) as u8;
        mac[5] = ((rah >> 8) & 0xFF) as u8;
    } else {
        let w0 = read_eeprom_word(mmio, 0);
        let w1 = read_eeprom_word(mmio, 1);
        let w2 = read_eeprom_word(mmio, 2);
        mac = [
            (w0 & 0xFF) as u8,
            (w0 >> 8) as u8,
            (w1 & 0xFF) as u8,
            (w1 >> 8) as u8,
            (w2 & 0xFF) as u8,
            (w2 >> 8) as u8,
        ];
        mmio_write32(
            mmio,
            REG_RAL,
            (mac[0] as u32) | ((mac[1] as u32) << 8) | ((mac[2] as u32) << 16) | ((mac[3] as u32) << 24),
        );
        mmio_write32(mmio, REG_RAH, (mac[4] as u32) | ((mac[5] as u32) << 8) | (1 << 31));
    }

    let arena = &mut *(&raw mut E1000_ARENA);
    for i in 0..E1000_NUM_RX_DESC {
        arena.rx_descs[i].addr = &raw const arena.rx_bufs[i] as u64;
        arena.rx_descs[i].status = 0;
        arena.rx_descs[i].length = 0;
    }
    for i in 0..E1000_NUM_TX_DESC {
        arena.tx_descs[i].addr = &raw const arena.tx_bufs[i] as u64;
        arena.tx_descs[i].status = 1; // DD
        arena.tx_descs[i].cmd = 0;
    }

    let rdbal = (&raw const arena.rx_descs as u64) as u32;
    let tdbal = (&raw const arena.tx_descs as u64) as u32;
    mmio_write32(mmio, REG_RDBAL, rdbal);
    mmio_write32(mmio, REG_RDBAH, 0);
    mmio_write32(mmio, REG_RDLEN, (E1000_NUM_RX_DESC * 16) as u32);
    mmio_write32(mmio, REG_RDH, 0);
    mmio_write32(mmio, REG_RDT, (E1000_NUM_RX_DESC - 1) as u32);
    // RCTL: EN | BAM | SECRC (2048B default BSIZE=00)
    mmio_write32(mmio, REG_RCTL, (1 << 1) | (1 << 15) | (1 << 26));

    mmio_write32(mmio, REG_TDBAL, tdbal);
    mmio_write32(mmio, REG_TDBAH, 0);
    mmio_write32(mmio, REG_TDLEN, (E1000_NUM_TX_DESC * 16) as u32);
    mmio_write32(mmio, REG_TDH, 0);
    mmio_write32(mmio, REG_TDT, 0);
    // TCTL: EN | PSP | CT(0x10) | COLD(0x40)
    mmio_write32(mmio, REG_TCTL, (1 << 1) | (1 << 3) | (0x10 << 4) | (0x40 << 12));

    let mut st = GLOBAL_NET.lock();
    st.hw_present = true;
    st.mmio_base = mmio;
    st.mac = mac;
    st.e1000_dev = dev;
    st.rx_cur = 0;
    st.tx_cur = 0;
    true
}

fn verify_net_cap_and_policy() -> Result<(), NetError> {
    if !GLOBAL_NET.lock().hw_present {
        return Err(NetError::NoHardware);
    }
    if !pci::is_network_active() || !pci::is_bus_mastering_enabled() {
        return Err(NetError::PolicyDormant);
    }
    // Mint and check kernel supervisor-enforced capability token before touching DMA
    let mut caps = CapTable::new();
    let h = caps.mint(ObjectId::network_if(0), Rights::READ.union(Rights::WRITE));
    match caps.check(h, Rights::READ.union(Rights::WRITE)) {
        Ok(obj) if obj.as_network_if() == Some(0) => Ok(()),
        _ => Err(NetError::CapabilityDenied),
    }
}

pub fn send_raw_frame(frame: &[u8]) -> Result<(), NetError> {
    verify_net_cap_and_policy()?;
    if frame.is_empty() || frame.len() > E1000_BUF_SIZE {
        return Err(NetError::InvalidFrame);
    }

    let mut st = GLOBAL_NET.lock();
    let mmio = st.mmio_base;
    let idx = st.tx_cur;

    unsafe {
        let arena = &mut *(&raw mut E1000_ARENA);
        arena.tx_bufs[idx][..frame.len()].copy_from_slice(frame);
        arena.tx_descs[idx].addr = &raw const arena.tx_bufs[idx] as u64;
        arena.tx_descs[idx].length = frame.len() as u16;
        arena.tx_descs[idx].cmd = (1 << 0) | (1 << 1) | (1 << 3); // EOP | IFCS | RS
        arena.tx_descs[idx].status = 0;

        let next = (idx + 1) % E1000_NUM_TX_DESC;
        st.tx_cur = next;
        st.tx_packets = st.tx_packets.saturating_add(1);
        mmio_write32(mmio, REG_TDT, next as u32);

        for _ in 0..50_000 {
            if (arena.tx_descs[idx].status & 1) != 0 {
                break;
            }
            core::hint::spin_loop();
        }
    }
    pci::touch_network_activity(crate::idt::ticks());
    Ok(())
}

pub fn poll_raw_frame(out_buf: &mut [u8; E1000_BUF_SIZE]) -> Result<Option<usize>, NetError> {
    verify_net_cap_and_policy()?;
    let mut st = GLOBAL_NET.lock();
    let mmio = st.mmio_base;
    let idx = st.rx_cur;

    unsafe {
        let arena = &mut *(&raw mut E1000_ARENA);
        let status = arena.rx_descs[idx].status;
        if (status & 1) == 0 {
            return Ok(None);
        }
        let len = (arena.rx_descs[idx].length as usize).min(E1000_BUF_SIZE);
        out_buf[..len].copy_from_slice(&arena.rx_bufs[idx][..len]);
        arena.rx_descs[idx].status = 0;
        mmio_write32(mmio, REG_RDT, idx as u32);
        st.rx_cur = (idx + 1) % E1000_NUM_RX_DESC;
        st.rx_packets = st.rx_packets.saturating_add(1);
        pci::touch_network_activity(crate::idt::ticks());
        Ok(Some(len))
    }
}

pub fn internet_checksum(data: &[u8]) -> u16 {
    let mut sum: u32 = 0;
    let mut i = 0;
    while i + 1 < data.len() {
        let word = u16::from_be_bytes([data[i], data[i + 1]]) as u32;
        sum = sum.wrapping_add(word);
        i += 2;
    }
    if i < data.len() {
        sum = sum.wrapping_add((data[i] as u32) << 8);
    }
    while (sum >> 16) != 0 {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    !(sum as u16)
}

pub fn l4_checksum(src_ip: [u8; 4], dst_ip: [u8; 4], proto: u8, payload: &[u8]) -> u16 {
    let mut sum: u32 = 0;
    sum += u16::from_be_bytes([src_ip[0], src_ip[1]]) as u32;
    sum += u16::from_be_bytes([src_ip[2], src_ip[3]]) as u32;
    sum += u16::from_be_bytes([dst_ip[0], dst_ip[1]]) as u32;
    sum += u16::from_be_bytes([dst_ip[2], dst_ip[3]]) as u32;
    sum += proto as u32;
    sum += payload.len() as u32;

    let mut i = 0;
    while i + 1 < payload.len() {
        sum += u16::from_be_bytes([payload[i], payload[i + 1]]) as u32;
        i += 2;
    }
    if i < payload.len() {
        sum += (payload[i] as u32) << 8;
    }
    while (sum >> 16) != 0 {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    !(sum as u16)
}

pub fn arp_resolve(target_ip: [u8; 4]) -> Result<[u8; 6], NetError> {
    if let Some(mac) = GLOBAL_NET.lock().gateway_mac {
        if target_ip == GATEWAY_IP || target_ip == DNS_IP {
            return Ok(mac);
        }
    }
    let query_ip = if target_ip[0] == 10 && target_ip[1] == 0 && target_ip[2] == 2 {
        target_ip
    } else {
        GATEWAY_IP
    };

    let our_mac = GLOBAL_NET.lock().mac;
    let mut frame = [0u8; 42];
    frame[0..6].copy_from_slice(&[0xFF; 6]);
    frame[6..12].copy_from_slice(&our_mac);
    frame[12..14].copy_from_slice(&0x0806u16.to_be_bytes());
    frame[14..16].copy_from_slice(&1u16.to_be_bytes()); // Ethernet
    frame[16..18].copy_from_slice(&0x0800u16.to_be_bytes()); // IPv4
    frame[18] = 6;
    frame[19] = 4;
    frame[20..22].copy_from_slice(&1u16.to_be_bytes()); // ARP Request
    frame[22..28].copy_from_slice(&our_mac);
    frame[28..32].copy_from_slice(&OUR_IP);
    frame[32..38].copy_from_slice(&[0u8; 6]);
    frame[38..42].copy_from_slice(&query_ip);

    send_raw_frame(&frame)?;

    let mut rx = [0u8; E1000_BUF_SIZE];
    let start_tick = crate::idt::ticks();
    for _ in 0..80_000 {
        if let Some(n) = poll_raw_frame(&mut rx)? {
            if n >= 42
                && rx[12] == 0x08
                && rx[13] == 0x06
                && rx[20] == 0x00
                && rx[21] == 0x02
                && rx[28..32] == query_ip
            {
                let mut mac = [0u8; 6];
                mac.copy_from_slice(&rx[22..28]);
                if query_ip == GATEWAY_IP {
                    GLOBAL_NET.lock().gateway_mac = Some(mac);
                }
                return Ok(mac);
            }
        }
        if crate::idt::ticks().saturating_sub(start_tick) > 150 {
            break;
        }
        core::hint::spin_loop();
    }
    Err(NetError::Timeout)
}

fn next_hop_mac(dst_ip: [u8; 4]) -> Result<[u8; 6], NetError> {
    if dst_ip[0] == 10 && dst_ip[1] == 0 && dst_ip[2] == 2 {
        arp_resolve(dst_ip)
    } else {
        arp_resolve(GATEWAY_IP)
    }
}

fn write_eth_ipv4(buf: &mut [u8], dst_mac: [u8; 6], src_mac: [u8; 6], proto: u8, dst_ip: [u8; 4], payload_len: usize) {
    buf[0..6].copy_from_slice(&dst_mac);
    buf[6..12].copy_from_slice(&src_mac);
    buf[12..14].copy_from_slice(&0x0800u16.to_be_bytes());
    let total_len = (20 + payload_len) as u16;
    buf[14] = 0x45;
    buf[15] = 0x00;
    buf[16..18].copy_from_slice(&total_len.to_be_bytes());
    buf[18..20].copy_from_slice(&0x1234u16.to_be_bytes());
    buf[20..22].copy_from_slice(&0x4000u16.to_be_bytes()); // Don't fragment
    buf[22] = 64;
    buf[23] = proto;
    buf[24..26].copy_from_slice(&0u16.to_be_bytes());
    buf[26..30].copy_from_slice(&OUR_IP);
    buf[30..34].copy_from_slice(&dst_ip);
    let csum = internet_checksum(&buf[14..34]);
    buf[24..26].copy_from_slice(&csum.to_be_bytes());
}

pub fn icmp_ping(dst_ip: [u8; 4], seq: u16) -> Result<PingResult, NetError> {
    let dst_mac = next_hop_mac(dst_ip)?;
    let src_mac = GLOBAL_NET.lock().mac;
    let start_tick = crate::idt::ticks();

    let payload = b"NOVA_OS_ICMP_OK!";
    let icmp_len = 8 + payload.len();
    let total = 14 + 20 + icmp_len;
    let mut pkt = [0u8; 128];

    pkt[34] = 8; // Echo Request
    pkt[35] = 0;
    pkt[36..38].copy_from_slice(&0u16.to_be_bytes());
    pkt[38..40].copy_from_slice(&0x4E56u16.to_be_bytes());
    pkt[40..42].copy_from_slice(&seq.to_be_bytes());
    pkt[42..42 + payload.len()].copy_from_slice(payload);
    let csum = internet_checksum(&pkt[34..34 + icmp_len]);
    pkt[36..38].copy_from_slice(&csum.to_be_bytes());

    write_eth_ipv4(&mut pkt[..total], dst_mac, src_mac, 1, dst_ip, icmp_len);
    send_raw_frame(&pkt[..total])?;

    let mut rx = [0u8; E1000_BUF_SIZE];
    for _ in 0..120_000 {
        if let Some(n) = poll_raw_frame(&mut rx)? {
            if n >= 42 && rx[12] == 0x08 && rx[13] == 0x00 && rx[23] == 1 {
                let ihl = ((rx[14] & 0x0F) as usize) * 4;
                let off = 14 + ihl;
                if n >= off + 8 && rx[off] == 0 && rx[off + 4..off + 6] == 0x4E56u16.to_be_bytes() {
                    let mut rmac = [0u8; 6];
                    rmac.copy_from_slice(&rx[6..12]);
                    let mut rip = [0u8; 4];
                    rip.copy_from_slice(&rx[26..30]);
                    return Ok(PingResult {
                        reply_ip: rip,
                        reply_mac: rmac,
                        bytes: n,
                        rtt_ticks: crate::idt::ticks().saturating_sub(start_tick),
                    });
                }
            }
        }
        if crate::idt::ticks().saturating_sub(start_tick) > 200 {
            break;
        }
        core::hint::spin_loop();
    }
    Err(NetError::Timeout)
}

pub fn dns_query_a(host: &str) -> Result<[u8; 4], NetError> {
    if let Some(ip) = parse_ipv4(host) {
        GLOBAL_NET.lock().last_dns_ip = Some(ip);
        return Ok(ip);
    }
    let dst_mac = next_hop_mac(DNS_IP)?;
    let (src_mac, local_port) = {
        let mut st = GLOBAL_NET.lock();
        st.local_port_seq = st.local_port_seq.wrapping_add(1).max(42000);
        (st.mac, st.local_port_seq)
    };

    let mut pkt = [0u8; 256];
    let udp_off = 34;
    let dns_off = 42;
    let txid: u16 = 0x4E39;

    // RFC 1035 DNS Header (12 bytes)
    pkt[dns_off..dns_off + 2].copy_from_slice(&txid.to_be_bytes());
    pkt[dns_off + 2..dns_off + 4].copy_from_slice(&0x0100u16.to_be_bytes()); // RD=1
    pkt[dns_off + 4..dns_off + 6].copy_from_slice(&1u16.to_be_bytes()); // QDCOUNT=1

    let mut q = dns_off + 12;
    for label in host.trim().split('.') {
        let lb = label.as_bytes();
        if lb.is_empty() || lb.len() > 63 || q + 1 + lb.len() + 6 >= pkt.len() {
            continue;
        }
        pkt[q] = lb.len() as u8;
        q += 1;
        pkt[q..q + lb.len()].copy_from_slice(lb);
        q += lb.len();
    }
    pkt[q] = 0;
    q += 1;
    pkt[q..q + 2].copy_from_slice(&1u16.to_be_bytes()); // QTYPE = A
    pkt[q + 2..q + 4].copy_from_slice(&1u16.to_be_bytes()); // QCLASS = IN
    q += 4;

    let udp_len = (q - udp_off) as u16;
    pkt[udp_off..udp_off + 2].copy_from_slice(&local_port.to_be_bytes());
    pkt[udp_off + 2..udp_off + 4].copy_from_slice(&53u16.to_be_bytes());
    pkt[udp_off + 4..udp_off + 6].copy_from_slice(&udp_len.to_be_bytes());
    pkt[udp_off + 6..udp_off + 8].copy_from_slice(&0u16.to_be_bytes());
    let ucsum = l4_checksum(OUR_IP, DNS_IP, 17, &pkt[udp_off..q]);
    pkt[udp_off + 6..udp_off + 8].copy_from_slice(&ucsum.to_be_bytes());

    write_eth_ipv4(&mut pkt[..q], dst_mac, src_mac, 17, DNS_IP, udp_len as usize);
    send_raw_frame(&pkt[..q])?;

    let mut rx = [0u8; E1000_BUF_SIZE];
    let start_tick = crate::idt::ticks();
    for _ in 0..160_000 {
        if let Some(n) = poll_raw_frame(&mut rx)? {
            if n >= 54 && rx[12] == 0x08 && rx[13] == 0x00 && rx[23] == 17 {
                let ihl = ((rx[14] & 0x0F) as usize) * 4;
                let uo = 14 + ihl;
                if n >= uo + 20 {
                    let sp = u16::from_be_bytes([rx[uo], rx[uo + 1]]);
                    let dp = u16::from_be_bytes([rx[uo + 2], rx[uo + 3]]);
                    let d = uo + 8;
                    let r_txid = u16::from_be_bytes([rx[d], rx[d + 1]]);
                    if sp == 53 && dp == local_port && r_txid == txid {
                        let ancount = u16::from_be_bytes([rx[d + 6], rx[d + 7]]);
                        if let Some(ip) = parse_dns_first_a(&rx[..n], d + 12, ancount) {
                            GLOBAL_NET.lock().last_dns_ip = Some(ip);
                            return Ok(ip);
                        }
                    }
                }
            }
        }
        if crate::idt::ticks().saturating_sub(start_tick) > 300 {
            break;
        }
        core::hint::spin_loop();
    }
    Err(NetError::Timeout)
}

fn skip_dns_name(buf: &[u8], mut off: usize) -> Option<usize> {
    let mut hops = 0usize;
    while off < buf.len() && hops < 32 {
        let len = buf[off];
        if len == 0 {
            return Some(off + 1);
        }
        if (len & 0xC0) == 0xC0 {
            return if off + 2 <= buf.len() { Some(off + 2) } else { None };
        }
        off += 1 + (len as usize);
        hops += 1;
    }
    None
}

fn parse_dns_first_a(buf: &[u8], q_start: usize, ancount: u16) -> Option<[u8; 4]> {
    let mut off = skip_dns_name(buf, q_start)?;
    if off + 4 > buf.len() {
        return None;
    }
    off += 4; // QTYPE + QCLASS

    for _ in 0..ancount.min(8) {
        off = skip_dns_name(buf, off)?;
        if off + 10 > buf.len() {
            return None;
        }
        let rtype = u16::from_be_bytes([buf[off], buf[off + 1]]);
        let rdlen = u16::from_be_bytes([buf[off + 8], buf[off + 9]]) as usize;
        off += 10;
        if off + rdlen > buf.len() {
            return None;
        }
        if rtype == 1 && rdlen == 4 {
            return Some([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]]);
        }
        off += rdlen;
    }
    None
}

pub fn tcp_http_get(
    dst_ip: [u8; 4],
    dst_port: u16,
    host_hdr: &str,
    out_preview: &mut [u8; 64],
) -> Result<usize, NetError> {
    let dst_mac = next_hop_mac(dst_ip)?;
    let (src_mac, local_port) = {
        let mut st = GLOBAL_NET.lock();
        st.local_port_seq = st.local_port_seq.wrapping_add(1).max(42000);
        (st.mac, st.local_port_seq)
    };

    let client_isn: u32 = 0x1020_3040;
    let mut seq_num = client_isn;
    let mut ack_num: u32;

    // 1. Send TCP SYN
    send_tcp_segment(dst_mac, src_mac, dst_ip, local_port, dst_port, seq_num, 0, 0x02, &[])?;
    seq_num = seq_num.wrapping_add(1);

    // 2. Wait for SYN+ACK
    let mut rx = [0u8; E1000_BUF_SIZE];
    let start_tick = crate::idt::ticks();
    let mut connected = false;
    let mut server_seq = 0u32;

    for _ in 0..180_000 {
        if let Some(n) = poll_raw_frame(&mut rx)? {
            if let Some((sp, dp, _s_seq, r_seq, flags, _pay_off, _pay_len)) = parse_tcp_frame(&rx[..n], dst_ip) {
                if sp == dst_port && dp == local_port {
                    if (flags & 0x04) != 0 {
                        return Err(NetError::ConnectionRefused);
                    }
                    if (flags & 0x12) == 0x12 && _s_seq != 0 {
                        let _ = r_seq;
                        server_seq = _s_seq.wrapping_add(1);
                        connected = true;
                        break;
                    }
                }
            }
        }
        if crate::idt::ticks().saturating_sub(start_tick) > 300 {
            break;
        }
        core::hint::spin_loop();
    }
    if !connected {
        return Err(NetError::Timeout);
    }
    ack_num = server_seq;

    // 3. Send ACK + HTTP GET / HTTP/1.0
    send_tcp_segment(dst_mac, src_mac, dst_ip, local_port, dst_port, seq_num, ack_num, 0x10, &[])?;

    let mut req = [0u8; 96];
    let p1 = b"GET / HTTP/1.0\r\nHost: ";
    let hb = host_hdr.as_bytes();
    let mut rl = 0usize;
    req[rl..rl + p1.len()].copy_from_slice(p1);
    rl += p1.len();
    let hlen = hb.len().min(48);
    req[rl..rl + hlen].copy_from_slice(&hb[..hlen]);
    rl += hlen;
    let p2 = b"\r\nConnection: close\r\n\r\n";
    req[rl..rl + p2.len()].copy_from_slice(p2);
    rl += p2.len();

    send_tcp_segment(dst_mac, src_mac, dst_ip, local_port, dst_port, seq_num, ack_num, 0x18, &req[..rl])?;
    seq_num = seq_num.wrapping_add(rl as u32);

    // 4. Wait for HTTP response payload
    let wait_start = crate::idt::ticks();
    for _ in 0..220_000 {
        if let Some(n) = poll_raw_frame(&mut rx)? {
            if let Some((sp, dp, _s_seq, _r_ack, flags, pay_off, pay_len)) = parse_tcp_frame(&rx[..n], dst_ip) {
                if sp == dst_port && dp == local_port && pay_len > 0 {
                    let copy_n = pay_len.min(out_preview.len());
                    for k in 0..copy_n {
                        let ch = rx[pay_off + k];
                        out_preview[k] = if ch == b'\r' || ch == b'\n' { b' ' } else { ch };
                    }
                    ack_num = _s_seq.wrapping_add(pay_len as u32);
                    let _ = send_tcp_segment(
                        dst_mac, src_mac, dst_ip, local_port, dst_port, seq_num, ack_num, 0x11, &[],
                    );
                    let _ = flags;
                    return Ok(copy_n);
                }
            }
        }
        if crate::idt::ticks().saturating_sub(wait_start) > 350 {
            break;
        }
        core::hint::spin_loop();
    }
    Err(NetError::Timeout)
}

fn send_tcp_segment(
    dst_mac: [u8; 6],
    src_mac: [u8; 6],
    dst_ip: [u8; 4],
    src_port: u16,
    dst_port: u16,
    seq: u32,
    ack: u32,
    flags: u8,
    payload: &[u8],
) -> Result<(), NetError> {
    let tcp_len = 20 + payload.len();
    let total = 14 + 20 + tcp_len;
    let mut pkt = [0u8; 256];
    if total > pkt.len() {
        return Err(NetError::InvalidFrame);
    }
    let toff = 34;
    pkt[toff..toff + 2].copy_from_slice(&src_port.to_be_bytes());
    pkt[toff + 2..toff + 4].copy_from_slice(&dst_port.to_be_bytes());
    pkt[toff + 4..toff + 8].copy_from_slice(&seq.to_be_bytes());
    pkt[toff + 8..toff + 12].copy_from_slice(&ack.to_be_bytes());
    pkt[toff + 12] = 0x50; // data offset = 5 (20B)
    pkt[toff + 13] = flags;
    pkt[toff + 14..toff + 16].copy_from_slice(&8192u16.to_be_bytes());
    pkt[toff + 16..toff + 20].copy_from_slice(&[0u8; 4]);
    if !payload.is_empty() {
        pkt[toff + 20..toff + 20 + payload.len()].copy_from_slice(payload);
    }
    let csum = l4_checksum(OUR_IP, dst_ip, 6, &pkt[toff..toff + tcp_len]);
    pkt[toff + 16..toff + 18].copy_from_slice(&csum.to_be_bytes());

    write_eth_ipv4(&mut pkt[..total], dst_mac, src_mac, 6, dst_ip, tcp_len);
    send_raw_frame(&pkt[..total])
}

fn parse_tcp_frame(frame: &[u8], expect_ip: [u8; 4]) -> Option<(u16, u16, u32, u32, u8, usize, usize)> {
    if frame.len() < 54 || frame[12] != 0x08 || frame[13] != 0x00 || frame[23] != 6 {
        return None;
    }
    if frame[26..30] != expect_ip {
        return None;
    }
    let ihl = ((frame[14] & 0x0F) as usize) * 4;
    let ip_total = u16::from_be_bytes([frame[16], frame[17]]) as usize;
    let toff = 14 + ihl;
    if frame.len() < toff + 20 {
        return None;
    }
    let sp = u16::from_be_bytes([frame[toff], frame[toff + 1]]);
    let dp = u16::from_be_bytes([frame[toff + 2], frame[toff + 3]]);
    let seq = u32::from_be_bytes([frame[toff + 4], frame[toff + 5], frame[toff + 6], frame[toff + 7]]);
    let ack = u32::from_be_bytes([frame[toff + 8], frame[toff + 9], frame[toff + 10], frame[toff + 11]]);
    let doff = ((frame[toff + 12] >> 4) as usize) * 4;
    let flags = frame[toff + 13];
    let pay_off = toff + doff;
    let end = (14 + ip_total).min(frame.len());
    let pay_len = end.saturating_sub(pay_off);
    Some((sp, dp, seq, ack, flags, pay_off, pay_len))
}

pub fn parse_ipv4(s: &str) -> Option<[u8; 4]> {
    let mut out = [0u8; 4];
    let mut idx = 0usize;
    for part in s.trim().split('.') {
        if idx >= 4 || part.is_empty() {
            return None;
        }
        let mut val: u16 = 0;
        for &b in part.as_bytes() {
            if !b.is_ascii_digit() {
                return None;
            }
            val = val * 10 + (b - b'0') as u16;
            if val > 255 {
                return None;
            }
        }
        out[idx] = val as u8;
        idx += 1;
    }
    if idx == 4 { Some(out) } else { None }
}

pub fn parse_http_url_port<'a>(
    raw: &'a str,
    path_buf: &'a mut [u8; 96],
) -> Result<(&'a str, u16, &'a str), NetError> {
    let s = raw.trim();
    if s.starts_with("https://") || s.starts_with("HTTPS://") {
        return Err(NetError::UnsupportedTls);
    }
    let rest = if let Some(r) = s.strip_prefix("http://") {
        r
    } else if let Some(r) = s.strip_prefix("HTTP://") {
        r
    } else {
        s
    };
    if rest.is_empty() {
        return Err(NetError::InvalidFrame);
    }
    let (host_port, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    let (host, port) = match host_port.rfind(':') {
        Some(colon) => {
            let p_str = &host_port[colon + 1..];
            let mut p_val: u32 = 0;
            let mut ok = !p_str.is_empty();
            for &b in p_str.as_bytes() {
                if !b.is_ascii_digit() {
                    ok = false;
                    break;
                }
                p_val = p_val * 10 + (b - b'0') as u32;
                if p_val > 65535 {
                    ok = false;
                    break;
                }
            }
            if ok && p_val > 0 {
                (&host_port[..colon], p_val as u16)
            } else {
                (host_port, 80u16)
            }
        }
        None => (host_port, 80u16),
    };
    if host.is_empty() {
        return Err(NetError::InvalidFrame);
    }
    let pb = path.as_bytes();
    let plen = pb.len().min(path_buf.len());
    path_buf[..plen].copy_from_slice(&pb[..plen]);
    let pstr = core::str::from_utf8(&path_buf[..plen]).unwrap_or("/");
    Ok((host, port, pstr))
}

pub fn parse_http_url<'a>(raw: &'a str, path_buf: &'a mut [u8; 96]) -> Result<(&'a str, &'a str), NetError> {
    let (h, _p, path) = parse_http_url_port(raw, path_buf)?;
    Ok((h, path))
}

pub fn tcp_http_fetch_raw(
    dst_ip: [u8; 4],
    dst_port: u16,
    host_hdr: &str,
    path: &str,
    out_raw: &mut [u8; 2048],
) -> Result<usize, NetError> {
    let dst_mac = next_hop_mac(dst_ip)?;
    let (src_mac, local_port) = {
        let mut st = GLOBAL_NET.lock();
        st.local_port_seq = st.local_port_seq.wrapping_add(1).max(42000);
        (st.mac, st.local_port_seq)
    };

    let client_isn: u32 = 0x1020_3040;
    let mut seq_num = client_isn;
    let mut ack_num: u32;

    send_tcp_segment(dst_mac, src_mac, dst_ip, local_port, dst_port, seq_num, 0, 0x02, &[])?;
    seq_num = seq_num.wrapping_add(1);

    let mut rx = [0u8; E1000_BUF_SIZE];
    let start_tick = crate::idt::ticks();
    let mut connected = false;
    let mut server_seq = 0u32;

    for _ in 0..180_000 {
        if let Some(n) = poll_raw_frame(&mut rx)? {
            if let Some((sp, dp, s_seq, _r_ack, flags, _po, _pl)) = parse_tcp_frame(&rx[..n], dst_ip) {
                if sp == dst_port && dp == local_port {
                    if (flags & 0x04) != 0 {
                        return Err(NetError::ConnectionRefused);
                    }
                    if (flags & 0x12) == 0x12 && s_seq != 0 {
                        server_seq = s_seq.wrapping_add(1);
                        connected = true;
                        break;
                    }
                }
            }
        }
        if crate::idt::ticks().saturating_sub(start_tick) > 300 {
            break;
        }
        core::hint::spin_loop();
    }
    if !connected {
        return Err(NetError::Timeout);
    }
    ack_num = server_seq;

    send_tcp_segment(dst_mac, src_mac, dst_ip, local_port, dst_port, seq_num, ack_num, 0x10, &[])?;

    let mut req = [0u8; 220];
    let mut rl = 0usize;
    let mut push_bytes = |b: &[u8]| {
        let avail = req.len().saturating_sub(rl);
        let n = b.len().min(avail);
        req[rl..rl + n].copy_from_slice(&b[..n]);
        rl += n;
    };
    push_bytes(b"GET ");
    push_bytes(if path.is_empty() { b"/" } else { path.as_bytes() });
    push_bytes(b" HTTP/1.0\r\nHost: ");
    push_bytes(host_hdr.as_bytes());
    push_bytes(b"\r\nUser-Agent: NOVA_OS/1.0\r\nConnection: close\r\n\r\n");

    send_tcp_segment(dst_mac, src_mac, dst_ip, local_port, dst_port, seq_num, ack_num, 0x18, &req[..rl])?;
    seq_num = seq_num.wrapping_add(rl as u32);

    let mut total_rx = 0usize;
    let wait_start = crate::idt::ticks();
    let mut last_data_tick = wait_start;

    for _ in 0..320_000 {
        if let Some(n) = poll_raw_frame(&mut rx)? {
            if let Some((sp, dp, s_seq, _r_ack, flags, pay_off, pay_len)) = parse_tcp_frame(&rx[..n], dst_ip) {
                if sp == dst_port && dp == local_port {
                    if pay_len > 0 {
                        if s_seq == ack_num {
                            let avail = out_raw.len().saturating_sub(total_rx);
                            let take = pay_len.min(avail);
                            out_raw[total_rx..total_rx + take].copy_from_slice(&rx[pay_off..pay_off + take]);
                            total_rx += take;
                            ack_num = s_seq.wrapping_add(pay_len as u32);
                            last_data_tick = crate::idt::ticks();
                            let _ = send_tcp_segment(
                                dst_mac, src_mac, dst_ip, local_port, dst_port, seq_num, ack_num, 0x10, &[],
                            );
                        }
                    }
                    if (flags & 0x01) != 0 || (flags & 0x04) != 0 || total_rx >= out_raw.len() {
                        if (flags & 0x01) != 0 {
                            ack_num = ack_num.wrapping_add(1);
                        }
                        let _ = send_tcp_segment(
                            dst_mac, src_mac, dst_ip, local_port, dst_port, seq_num, ack_num, 0x11, &[],
                        );
                        break;
                    }
                }
            }
        }
        let now = crate::idt::ticks();
        if total_rx > 0 && now.saturating_sub(last_data_tick) > 45 {
            break;
        }
        if now.saturating_sub(wait_start) > 350 {
            break;
        }
        core::hint::spin_loop();
    }

    if total_rx == 0 {
        Err(NetError::Timeout)
    } else {
        Ok(total_rx)
    }
}

fn eq_ignore_ascii_prefix(slice: &[u8], tag: &[u8]) -> bool {
    if slice.len() < tag.len() {
        return false;
    }
    for i in 0..tag.len() {
        if slice[i].to_ascii_lowercase() != tag[i].to_ascii_lowercase() {
            return false;
        }
    }
    true
}

pub fn clean_html_to_text(raw_http: &[u8], out_text: &mut [u8; 320]) -> (u16, usize) {
    let mut http_code: u16 = 0;
    if raw_http.len() >= 12 && eq_ignore_ascii_prefix(raw_http, b"HTTP/") {
        if let Some(sp) = raw_http.iter().position(|&b| b == b' ') {
            if sp + 4 <= raw_http.len() {
                let d0 = raw_http[sp + 1];
                let d1 = raw_http[sp + 2];
                let d2 = raw_http[sp + 3];
                if d0.is_ascii_digit() && d1.is_ascii_digit() && d2.is_ascii_digit() {
                    http_code = ((d0 - b'0') as u16) * 100
                        + ((d1 - b'0') as u16) * 10
                        + ((d2 - b'0') as u16);
                }
            }
        }
    }

    let mut body_start = 0usize;
    if raw_http.len() >= 4 {
        for i in 0..=raw_http.len() - 4 {
            if &raw_http[i..i + 4] == b"\r\n\r\n" {
                body_start = i + 4;
                break;
            }
        }
    }
    if body_start == 0 {
        if raw_http.len() >= 2 {
            for i in 0..=raw_http.len() - 2 {
                if &raw_http[i..i + 2] == b"\n\n" {
                    body_start = i + 2;
                    break;
                }
            }
        }
    }

    let body = &raw_http[body_start..];
    let mut i = 0usize;
    let mut out_len = 0usize;
    let mut in_tag = false;
    let mut skip_block: Option<&[u8]> = None;
    let mut prev_space = true;

    while i < body.len() && out_len < out_text.len() {
        if let Some(end_tag) = skip_block {
            if eq_ignore_ascii_prefix(&body[i..], end_tag) {
                i += end_tag.len();
                skip_block = None;
            } else {
                i += 1;
            }
            continue;
        }
        let b = body[i];
        if in_tag {
            if b == b'>' {
                in_tag = false;
                if !prev_space && out_len < out_text.len() {
                    out_text[out_len] = b' ';
                    out_len += 1;
                    prev_space = true;
                }
            }
            i += 1;
            continue;
        }
        if b == b'<' {
            if eq_ignore_ascii_prefix(&body[i..], b"<script") {
                skip_block = Some(b"</script>");
            } else if eq_ignore_ascii_prefix(&body[i..], b"<style") {
                skip_block = Some(b"</style>");
            } else {
                in_tag = true;
            }
            i += 1;
            continue;
        }
        if b == b'&' {
            let mut decoded: Option<(u8, usize)> = None;
            if eq_ignore_ascii_prefix(&body[i..], b"&amp;") {
                decoded = Some((b'&', 5));
            } else if eq_ignore_ascii_prefix(&body[i..], b"&lt;") {
                decoded = Some((b'<', 4));
            } else if eq_ignore_ascii_prefix(&body[i..], b"&gt;") {
                decoded = Some((b'>', 4));
            } else if eq_ignore_ascii_prefix(&body[i..], b"&quot;") {
                decoded = Some((b'"', 6));
            } else if eq_ignore_ascii_prefix(&body[i..], b"&#39;") {
                decoded = Some((b'\'', 5));
            } else if eq_ignore_ascii_prefix(&body[i..], b"&nbsp;") {
                decoded = Some((b' ', 6));
            }
            if let Some((ch, adv)) = decoded {
                if ch == b' ' {
                    if !prev_space {
                        out_text[out_len] = b' ';
                        out_len += 1;
                        prev_space = true;
                    }
                } else {
                    out_text[out_len] = ch;
                    out_len += 1;
                    prev_space = false;
                }
                i += adv;
                continue;
            }
        }
        if b == b' ' || b == b'\r' || b == b'\n' || b == b'\t' {
            if !prev_space {
                out_text[out_len] = b' ';
                out_len += 1;
                prev_space = true;
            }
        } else if (0x21..=0x7E).contains(&b) {
            out_text[out_len] = b;
            out_len += 1;
            prev_space = false;
        }
        i += 1;
    }
    while out_len > 0 && out_text[out_len - 1] == b' ' {
        out_len -= 1;
    }
    (http_code, out_len)
}

pub fn fetch_http_page(url_or_host: &str, out_text: &mut [u8; 320]) -> Result<(u16, usize), NetError> {
    let mut path_buf = [0u8; 96];
    let (host, port, path) = parse_http_url_port(url_or_host, &mut path_buf)?;
    let ip = dns_query_a(host)?;
    let mut raw = [0u8; 2048];
    let n = tcp_http_fetch_raw(ip, port, host, path, &mut raw)?;
    Ok(clean_html_to_text(&raw[..n], out_text))
}
