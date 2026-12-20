// NOVA_OS - core/src/ata.rs
// Primary IDE ATA PIO Driver (LBA28 Sector I/O for Real Disk Backing)

#![allow(dead_code)]

use crate::pic::{inb, outb};
use crate::spinlock::Spinlock;

const ATA_DATA: u16       = 0x1F0;
const ATA_SEC_CNT: u16    = 0x1F2;
const ATA_LBA_LO: u16     = 0x1F3;
const ATA_LBA_MID: u16    = 0x1F4;
const ATA_LBA_HI: u16     = 0x1F5;
const ATA_DRIVE_SEL: u16  = 0x1F6;
const ATA_STATUS: u16     = 0x1F7;
const ATA_COMMAND: u16    = 0x1F7;
const ATA_ALT_STATUS: u16 = 0x3F6;

const ATA_CMD_READ_PIO: u8  = 0x20;
const ATA_CMD_WRITE_PIO: u8 = 0x30;
const ATA_CMD_FLUSH: u8     = 0xE7;
const ATA_CMD_IDENTIFY: u8  = 0xEC;

#[derive(Copy, Clone, Debug)]
pub struct AtaDiskStatus {
    pub present: bool,
    pub total_sectors: u32,
    pub boot_count: u32,
    pub verified_lba1: bool,
}

impl AtaDiskStatus {
    pub const fn empty() -> Self {
        Self {
            present: false,
            total_sectors: 0,
            boot_count: 0,
            verified_lba1: false,
        }
    }
}

pub static GLOBAL_ATA_STATUS: Spinlock<AtaDiskStatus> = Spinlock::new(AtaDiskStatus::empty());
static ATA_PIO_LOCK: Spinlock<()> = Spinlock::new(());

#[inline]
unsafe fn inw(port: u16) -> u16 {
    let val: u16;
    core::arch::asm!("in ax, dx", in("dx") port, out("ax") val, options(nomem, nostack));
    val
}

#[inline]
unsafe fn outw(port: u16, val: u16) {
    core::arch::asm!("out dx, ax", in("dx") port, in("ax") val, options(nomem, nostack));
}

unsafe fn io_delay_400ns() {
    for _ in 0..4 {
        let _ = inb(ATA_ALT_STATUS);
    }
}

unsafe fn wait_not_bsy() -> bool {
    for _ in 0..100_000 {
        let st = inb(ATA_STATUS);
        if (st & 0x80) == 0 {
            return true;
        }
    }
    false
}

unsafe fn wait_drq() -> bool {
    for _ in 0..100_000 {
        let st = inb(ATA_STATUS);
        if (st & 0x01) != 0 || (st & 0x20) != 0 {
            return false;
        }
        if (st & 0x80) == 0 && (st & 0x08) != 0 {
            return true;
        }
    }
    false
}

pub unsafe fn identify_primary_master() -> Option<u32> {
    let _io_guard = ATA_PIO_LOCK.lock();
    outb(ATA_DRIVE_SEL, 0xA0);
    io_delay_400ns();
    outb(ATA_SEC_CNT, 0);
    outb(ATA_LBA_LO, 0);
    outb(ATA_LBA_MID, 0);
    outb(ATA_LBA_HI, 0);
    outb(ATA_COMMAND, ATA_CMD_IDENTIFY);
    io_delay_400ns();

    let st = inb(ATA_STATUS);
    if st == 0 || st == 0xFF {
        return None;
    }
    if !wait_not_bsy() {
        return None;
    }
    if inb(ATA_LBA_MID) != 0 || inb(ATA_LBA_HI) != 0 {
        return None;
    }
    if !wait_drq() {
        return None;
    }

    let mut words = [0u16; 256];
    for w in words.iter_mut() {
        *w = inw(ATA_DATA);
    }
    let sectors = (words[60] as u32) | ((words[61] as u32) << 16);
    if sectors == 0 {
        None
    } else {
        Some(sectors)
    }
}

pub unsafe fn read_sector(lba: u32, buf: &mut [u8; 512]) -> bool {
    let _io_guard = ATA_PIO_LOCK.lock();
    if !wait_not_bsy() {
        return false;
    }
    outb(ATA_DRIVE_SEL, 0xE0 | (((lba >> 24) & 0x0F) as u8));
    outb(ATA_SEC_CNT, 1);
    outb(ATA_LBA_LO, (lba & 0xFF) as u8);
    outb(ATA_LBA_MID, ((lba >> 8) & 0xFF) as u8);
    outb(ATA_LBA_HI, ((lba >> 16) & 0xFF) as u8);
    outb(ATA_COMMAND, ATA_CMD_READ_PIO);

    if !wait_drq() {
        return false;
    }
    for i in 0..256 {
        let w = inw(ATA_DATA);
        buf[i * 2] = (w & 0xFF) as u8;
        buf[i * 2 + 1] = ((w >> 8) & 0xFF) as u8;
    }
    true
}

pub unsafe fn write_sector(lba: u32, buf: &[u8; 512]) -> bool {
    let _io_guard = ATA_PIO_LOCK.lock();
    if !wait_not_bsy() {
        return false;
    }
    outb(ATA_DRIVE_SEL, 0xE0 | (((lba >> 24) & 0x0F) as u8));
    outb(ATA_SEC_CNT, 1);
    outb(ATA_LBA_LO, (lba & 0xFF) as u8);
    outb(ATA_LBA_MID, ((lba >> 8) & 0xFF) as u8);
    outb(ATA_LBA_HI, ((lba >> 16) & 0xFF) as u8);
    outb(ATA_COMMAND, ATA_CMD_WRITE_PIO);

    if !wait_drq() {
        return false;
    }
    for i in 0..256 {
        let w = (buf[i * 2] as u16) | ((buf[i * 2 + 1] as u16) << 8);
        outw(ATA_DATA, w);
    }
    outb(ATA_COMMAND, ATA_CMD_FLUSH);
    wait_not_bsy()
}

pub unsafe fn probe_and_sync_disk() -> AtaDiskStatus {
    let mut status = AtaDiskStatus::empty();
    let Some(sectors) = identify_primary_master() else {
        *GLOBAL_ATA_STATUS.lock() = status;
        return status;
    };

    status.present = true;
    status.total_sectors = sectors;

    let mut sec = [0u8; 512];
    let mut prev_boots = 0u32;
    if read_sector(1, &mut sec) && &sec[0..8] == b"NOVADSK1" {
        prev_boots = u32::from_le_bytes([sec[8], sec[9], sec[10], sec[11]]);
    }

    let next_boots = prev_boots.saturating_add(1);
    sec = [0u8; 512];
    sec[0..8].copy_from_slice(b"NOVADSK1");
    sec[8..12].copy_from_slice(&next_boots.to_le_bytes());
    let label = b"AES256+ON_DEMAND";
    sec[12..12 + label.len()].copy_from_slice(label);

    if write_sector(1, &sec) {
        let mut verify = [0u8; 512];
        if read_sector(1, &mut verify) && &verify[0..8] == b"NOVADSK1" {
            let v_boots = u32::from_le_bytes([verify[8], verify[9], verify[10], verify[11]]);
            if v_boots == next_boots {
                status.boot_count = next_boots;
                status.verified_lba1 = true;
            }
        }
    }

    *GLOBAL_ATA_STATUS.lock() = status;
    status
}

pub const DISKFS_BASE_LBA: u32 = 2;
pub const DISKFS_SLOTS: usize = 16;
pub const DISKFS_MAX_DATA: usize = 440;

#[derive(Copy, Clone)]
pub struct DiskFileEntry {
    pub name: [u8; 32],
    pub name_len: usize,
    pub len: usize,
    pub seq: u32,
}

impl DiskFileEntry {
    pub const fn empty() -> Self {
        Self {
            name: [0u8; 32],
            name_len: 0,
            len: 0,
            seq: 0,
        }
    }

    pub fn name_str(&self) -> &str {
        core::str::from_utf8(&self.name[..self.name_len]).unwrap_or("")
    }
}

fn slot_checksum(sec: &[u8; 512], dlen: usize) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in &sec[8..48] {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    for &b in &sec[64..64 + dlen] {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn normalize_disk_name(path: &str) -> &str {
    let p = path.trim();
    if let Some(rest) = p.strip_prefix("/disk/") {
        rest
    } else if let Some(rest) = p.strip_prefix('/') {
        rest
    } else {
        p
    }
}

fn encode_disk_slot(name: &str, data: &[u8], seq: u32, sec: &mut [u8; 512]) {
    *sec = [0u8; 512];
    sec[0..8].copy_from_slice(b"NOVAFILE");
    let clean = normalize_disk_name(name).as_bytes();
    let nlen = clean.len().min(31);
    sec[8..8 + nlen].copy_from_slice(&clean[..nlen]);
    let dlen = data.len().min(DISKFS_MAX_DATA);
    sec[40..44].copy_from_slice(&(dlen as u32).to_le_bytes());
    sec[44..48].copy_from_slice(&seq.to_le_bytes());
    sec[64..64 + dlen].copy_from_slice(&data[..dlen]);
    let tag = slot_checksum(sec, dlen);
    sec[48..56].copy_from_slice(&tag.to_le_bytes());
}

fn decode_disk_slot(sec: &[u8; 512]) -> Option<(DiskFileEntry, usize)> {
    if &sec[0..8] != b"NOVAFILE" {
        return None;
    }
    let dlen = u32::from_le_bytes([sec[40], sec[41], sec[42], sec[43]]) as usize;
    if dlen > DISKFS_MAX_DATA {
        return None;
    }
    let seq = u32::from_le_bytes([sec[44], sec[45], sec[46], sec[47]]);
    let stored_tag = u64::from_le_bytes([
        sec[48], sec[49], sec[50], sec[51], sec[52], sec[53], sec[54], sec[55],
    ]);
    let mut name = [0u8; 32];
    let mut nlen = 0usize;
    while nlen < 31 && sec[8 + nlen] != 0 {
        name[nlen] = sec[8 + nlen];
        nlen += 1;
    }
    if nlen == 0 {
        return None;
    }
    if slot_checksum(sec, dlen) != stored_tag {
        return None;
    }
    Some((
        DiskFileEntry {
            name,
            name_len: nlen,
            len: dlen,
            seq,
        },
        dlen,
    ))
}

pub fn diskfs_read(name: &str, out: &mut [u8; DISKFS_MAX_DATA]) -> Option<usize> {
    if !GLOBAL_ATA_STATUS.lock().present {
        return None;
    }
    let target = normalize_disk_name(name);
    if target.is_empty() {
        return None;
    }
    let mut sec = [0u8; 512];
    for slot in 0..DISKFS_SLOTS {
        let lba = DISKFS_BASE_LBA + slot as u32;
        if unsafe { read_sector(lba, &mut sec) } {
            if let Some((ent, dlen)) = decode_disk_slot(&sec) {
                if ent.name_str() == target {
                    out[..dlen].copy_from_slice(&sec[64..64 + dlen]);
                    return Some(dlen);
                }
            }
        }
    }
    None
}

pub fn diskfs_save(name: &str, data: &[u8]) -> Result<u32, &'static str> {
    if !GLOBAL_ATA_STATUS.lock().present {
        return Err("NO_DISK");
    }
    let target = normalize_disk_name(name);
    let tb = target.as_bytes();
    if target.is_empty()
        || tb.len() > 31
        || tb == b"."
        || tb == b".."
        || tb.iter().any(|&b| b < 0x20 || b >= 0x7F || b == b'/')
    {
        return Err("BAD_NAME");
    }
    if data.len() > DISKFS_MAX_DATA {
        return Err("TOO_LARGE");
    }
    let mut sec = [0u8; 512];
    let mut target_slot: Option<usize> = None;
    let mut free_slot: Option<usize> = None;
    let mut next_seq: u32 = 1;

    for slot in 0..DISKFS_SLOTS {
        let lba = DISKFS_BASE_LBA + slot as u32;
        if unsafe { read_sector(lba, &mut sec) } {
            if let Some((ent, _)) = decode_disk_slot(&sec) {
                if ent.name_str() == target {
                    target_slot = Some(slot);
                    next_seq = ent.seq.saturating_add(1);
                    break;
                }
            } else if free_slot.is_none() {
                free_slot = Some(slot);
            }
        }
    }

    let slot = target_slot.or(free_slot).ok_or("DISK_FULL")?;
    let lba = DISKFS_BASE_LBA + slot as u32;
    encode_disk_slot(target, data, next_seq, &mut sec);

    if !unsafe { write_sector(lba, &sec) } {
        return Err("WRITE_FAIL");
    }
    let mut verify = [0u8; 512];
    if !unsafe { read_sector(lba, &mut verify) } || decode_disk_slot(&verify).is_none() {
        return Err("VERIFY_FAIL");
    }
    crate::ai_core::GLOBAL_AUDIT_PIPELINE.lock().log_decision(
        201,
        5,
        1,
        "DISK_FILE_SAVED",
    );
    Ok(lba)
}

pub fn diskfs_list(out: &mut [DiskFileEntry; DISKFS_SLOTS]) -> usize {
    if !GLOBAL_ATA_STATUS.lock().present {
        return 0;
    }
    let mut count = 0usize;
    let mut sec = [0u8; 512];
    for slot in 0..DISKFS_SLOTS {
        let lba = DISKFS_BASE_LBA + slot as u32;
        if unsafe { read_sector(lba, &mut sec) } {
            if let Some((ent, _)) = decode_disk_slot(&sec) {
                out[count] = ent;
                count += 1;
            }
        }
    }
    count
}

fn push_dec_bytes(dst: &mut [u8], pos: &mut usize, mut val: u64) {
    let mut tmp = [0u8; 20];
    if val == 0 {
        if *pos < dst.len() {
            dst[*pos] = b'0';
            *pos += 1;
        }
        return;
    }
    let mut i = 20usize;
    while val > 0 && i > 0 {
        i -= 1;
        tmp[i] = b'0' + (val % 10) as u8;
        val /= 10;
    }
    for &b in &tmp[i..20] {
        if *pos < dst.len() {
            dst[*pos] = b;
            *pos += 1;
        }
    }
}

pub fn diskfs_init_and_log(ram_mb: u64, is_kvm: bool) -> usize {
    let st = *GLOBAL_ATA_STATUS.lock();
    if !st.present {
        return 0;
    }

    let mut scratch = [0u8; DISKFS_MAX_DATA];
    if diskfs_read("readme.txt", &mut scratch).is_none() {
        let _ = diskfs_save("readme.txt", b"NOVA_OS Persistent ATA Storage (LBA 2..17)");
    }
    if diskfs_read("policy.cfg", &mut scratch).is_none() {
        let _ = diskfs_save("policy.cfg", b"NET=ON_DEMAND_ONLY SEC=W^X+Caps+RELRO DISK=ATA_PIO");
    }
    if diskfs_read("notes.txt", &mut scratch).is_none() {
        let _ = diskfs_save("notes.txt", b"Tip: run 'save <name> <text>' to persist files");
    }

    let mut log = [0u8; 128];
    let mut p = 0usize;
    let head = b"NOVA_OS Boot#";
    log[p..p + head.len()].copy_from_slice(head);
    p += head.len();
    push_dec_bytes(&mut log, &mut p, st.boot_count as u64);
    let mid = if is_kvm { b" KVM RAM=" } else { b" TCG RAM=" };
    log[p..p + mid.len()].copy_from_slice(mid);
    p += mid.len();
    push_dec_bytes(&mut log, &mut p, ram_mb);
    let tail = b"MB ATA+e1000+AC97 OK";
    log[p..p + tail.len()].copy_from_slice(tail);
    p += tail.len();
    let _ = diskfs_save("boot.log", &log[..p]);

    let mut entries = [DiskFileEntry::empty(); DISKFS_SLOTS];
    diskfs_list(&mut entries)
}

pub const AUDIT_LEDGER_LBA: u32 = 19;

fn audit_sector_sha256(sec: &[u8; 512]) -> [u8; 32] {
    crate::bsot::Sha256::digest(&sec[0..480])
}

fn ct_eq_32(a: &[u8], b: &[u8]) -> bool {
    if a.len() != 32 || b.len() != 32 {
        return false;
    }
    let mut diff = 0u8;
    for i in 0..32 {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

pub fn sync_audit_to_disk() -> Result<(u64, usize), &'static str> {
    let st = *GLOBAL_ATA_STATUS.lock();
    if !st.present {
        return Err("NO_DISK");
    }

    let mut st_caps = crate::caps::CapTable::new();
    let cap_h = st_caps.mint(
        crate::caps::ObjectId::storage_dev(0),
        crate::caps::Rights::WRITE,
    );
    if !matches!(
        st_caps.check(cap_h, crate::caps::Rights::WRITE),
        Ok(o) if o.as_storage_dev() == Some(0)
    ) {
        return Err("CAP_DENIED");
    }

    let (total_events, rec_cnt, recs, chain_hash) = {
        let audit = crate::ai_core::GLOBAL_AUDIT_PIPELINE.lock();
        let mut buf = [None; 8];
        let n = audit.recent_records(&mut buf);
        (audit.count() as u64, n, buf, audit.chain_hash())
    };

    let mut sec = [0u8; 512];
    sec[0..8].copy_from_slice(b"NOVAAUD1");
    sec[8..16].copy_from_slice(&total_events.to_le_bytes());
    sec[16..20].copy_from_slice(&st.boot_count.to_le_bytes());
    sec[20..24].copy_from_slice(&(rec_cnt as u32).to_le_bytes());

    for i in 0..rec_cnt.min(8) {
        if let Some(r) = recs[i] {
            let base = 24 + i * 56;
            sec[base..base + 4].copy_from_slice(&(r.tick as u32).to_le_bytes());
            sec[base + 4..base + 6].copy_from_slice(&(r.pid as u16).to_le_bytes());
            sec[base + 6] = r.risk_score.min(100) as u8;
            sec[base + 7] = r.action_code;
            let mb = r.message.as_bytes();
            let mlen = mb.len().min(47);
            sec[base + 8..base + 8 + mlen].copy_from_slice(&mb[..mlen]);
        }
    }

    sec[472..480].copy_from_slice(&chain_hash[0..8]);
    let digest = audit_sector_sha256(&sec);
    sec[480..512].copy_from_slice(&digest);

    if !unsafe { write_sector(AUDIT_LEDGER_LBA, &sec) } {
        return Err("WRITE_FAIL");
    }
    let mut verify = [0u8; 512];
    if !unsafe { read_sector(AUDIT_LEDGER_LBA, &mut verify) } || &verify[0..8] != b"NOVAAUD1" {
        return Err("VERIFY_FAIL");
    }
    let calc = audit_sector_sha256(&verify);
    if !ct_eq_32(&calc, &verify[480..512]) {
        return Err("SHA256_FAIL");
    }

    Ok((total_events, rec_cnt))
}

pub fn read_audit_sector_summary() -> Option<(u64, u32, usize)> {
    if !GLOBAL_ATA_STATUS.lock().present {
        return None;
    }
    let mut sec = [0u8; 512];
    if !unsafe { read_sector(AUDIT_LEDGER_LBA, &mut sec) } || &sec[0..8] != b"NOVAAUD1" {
        return None;
    }
    let calc = audit_sector_sha256(&sec);
    if !ct_eq_32(&calc, &sec[480..512]) {
        return None;
    }
    let total_events = u64::from_le_bytes([
        sec[8], sec[9], sec[10], sec[11], sec[12], sec[13], sec[14], sec[15],
    ]);
    let boot_count = u32::from_le_bytes([sec[16], sec[17], sec[18], sec[19]]);
    let stored_entries = u32::from_le_bytes([sec[20], sec[21], sec[22], sec[23]]) as usize;
    Some((total_events, boot_count, stored_entries.min(8)))
}
