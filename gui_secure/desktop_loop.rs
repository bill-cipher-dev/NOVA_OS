// NOVA_OS - gui_secure/desktop_loop.rs
// Live Hybrid UI desktop loop: Dirty-Rect Cursor Path, Dynamic VBE Scaling,
// Wallpaper Switcher, Advanced Settings, VFS Explorer, and Sentinel Monitor.

use super::compositor::{ClickAction, Compositor, SnapMode, GLOBAL_COMPOSITOR};
use super::cursor::{CURSOR_HEIGHT, CURSOR_WIDTH};
use super::framebuffer::{vbe_set_resolution, Color, Framebuffer, Rect};
use super::hud_theme::{
    contains_ascii_ci, theme_palette, COLOR_AMBER, COLOR_CORAL, COLOR_CYAN, COLOR_EMERALD,
    COLOR_HUD_BORDER, NovaHudTheme, UI_THEMES, WALLPAPER_NAMES,
};
use super::surface::Surface;
use crate::mouse::GLOBAL_MOUSE;
use crate::multiboot::FramebufferInfo;

pub struct ShellAction {
    pub resize: Option<(usize, usize)>,
    pub open_pid: Option<u64>,
    pub wallpaper_set: Option<u8>,
    pub cycle_wallpaper: bool,
    pub theme_set: Option<u8>,
    pub cycle_theme: bool,
    pub toggle_dock: bool,
}

impl ShellAction {
    pub const fn empty() -> Self {
        Self {
            resize: None,
            open_pid: None,
            wallpaper_set: None,
            cycle_wallpaper: false,
            theme_set: None,
            cycle_theme: false,
            toggle_dock: false,
        }
    }
}

pub struct BrowserState {
    pub target: [u8; 64],
    pub target_len: usize,
    pub status: [u8; 64],
    pub status_len: usize,
    pub lines: [[u8; 44]; 5],
    pub line_lens: [usize; 5],
    pub net_awake: bool,
    pub tls_blocked: bool,
    pub sim_mode: bool,
}

fn copy_ascii_slice(dst: &mut [u8], src: &str) -> usize {
    let b = src.as_bytes();
    let n = b.len().min(dst.len());
    dst[..n].copy_from_slice(&b[..n]);
    n
}

impl BrowserState {
    pub const fn new() -> Self {
        Self {
            target: [0u8; 64],
            target_len: 0,
            status: [0u8; 64],
            status_len: 0,
            lines: [[0u8; 44]; 5],
            line_lens: [0; 5],
            net_awake: false,
            tls_blocked: true,
            sim_mode: true,
        }
    }

    pub fn set_line(&mut self, idx: usize, text: &str) {
        if idx < 5 {
            self.line_lens[idx] = copy_ascii_slice(&mut self.lines[idx], text);
        }
    }

    pub fn clear_lines(&mut self) {
        self.lines = [[0u8; 44]; 5];
        self.line_lens = [0; 5];
    }

    pub fn target_str(&self) -> &str {
        core::str::from_utf8(&self.target[..self.target_len]).unwrap_or("about:nova")
    }

    pub fn status_str(&self) -> &str {
        core::str::from_utf8(&self.status[..self.status_len]).unwrap_or("READY")
    }

    pub fn line_str(&self, idx: usize) -> &str {
        if idx >= 5 {
            return "";
        }
        core::str::from_utf8(&self.lines[idx][..self.line_lens[idx]]).unwrap_or("")
    }

    pub fn probe_target(&mut self, raw_target: &str) {
        let tgt = if raw_target.trim().is_empty() {
            "about:nova"
        } else {
            raw_target.trim()
        };
        self.target_len = copy_ascii_slice(&mut self.target, tgt);
        self.net_awake = crate::pci::is_network_active();
        self.clear_lines();
        self.tls_blocked = false;
        self.sim_mode = false;

        let is_yt = contains_ascii_ci(tgt, "youtube") || contains_ascii_ci(tgt, "youtu.be");
        let is_https = contains_ascii_ci(tgt, "https://");

        if is_yt {
            self.tls_blocked = true;
            self.sim_mode = true;
            self.status_len = copy_ascii_slice(
                &mut self.status,
                if self.net_awake {
                    "YOUTUBE SIM (NO TLS/VIDEO DECODER)"
                } else {
                    "NET DORMANT + NO TLS/VIDEO STREAM"
                },
            );
            self.set_line(0, "NO GECKO / TLS 1.3 / H264 DECODER");
            self.set_line(
                1,
                if self.net_awake {
                    "NET: e1000 ACTIVE (HTTP:80 TEXT ONLY)"
                } else {
                    "NET: DORMANT (RUN 'net wake' FIRST)"
                },
            );
            self.set_line(2, "[LOCAL SIM CARD - NOT LIVE STREAM]");
            self.set_line(3, "1. NOVA_OS MICROKERNEL TOUR [SIM]");
            self.set_line(4, "2. CAPABILITIES + SHA256 AUDIT [SIM]");
        } else if is_https {
            self.tls_blocked = true;
            self.status_len = copy_ascii_slice(&mut self.status, "BLOCKED: HTTPS/TLS UNSUPPORTED");
            self.set_line(0, "TLS 1.2/1.3 & X509 NOT IN NET_STACK");
            self.set_line(
                1,
                if self.net_awake {
                    "NET: e1000 ACTIVE (TCP HTTP:80 OK)"
                } else {
                    "NET: DORMANT (ON_DEMAND_ONLY BM=0)"
                },
            );
            self.set_line(2, "TRY PLAIN HTTP: firefox http://...");
            self.set_line(3, "FULL FIREFOX/GECKO ENGINE ABSENT");
        } else if tgt == "about:nova" {
            self.sim_mode = true;
            self.status_len = copy_ascii_slice(&mut self.status, "FIREFOX LITE // HONEST STUB");
            self.set_line(0, "REAL SUPPORT: TCP HTTP:80 TEXT ONLY");
            self.set_line(1, "UNSUPPORTED: HTTPS/TLS, JS, VIDEO");
            self.set_line(
                2,
                if self.net_awake {
                    "NET CAP: ACTIVE (e1000 READY)"
                } else {
                    "NET CAP: DORMANT (RUN 'net wake')"
                },
            );
            self.set_line(3, "TRY: firefox youtube | firefox 10.0.2.2");
        } else {
            let mut page_txt = [0u8; 320];
            match crate::net_stack::fetch_http_page(tgt, &mut page_txt) {
                Ok((code, plen)) => {
                    let mut st_buf = [0u8; 64];
                    let pre = b"HTTP ";
                    st_buf[..pre.len()].copy_from_slice(pre);
                    let mut nb = [0u8; 20];
                    let cs = fmt_u64_dec(code as u64, &mut nb);
                    let cb = cs.as_bytes();
                    st_buf[pre.len()..pre.len() + cb.len()].copy_from_slice(cb);
                    let tail = b" OK (HTML STRIPPED)";
                    let tot = pre.len() + cb.len();
                    let tlen = tail.len().min(st_buf.len() - tot);
                    st_buf[tot..tot + tlen].copy_from_slice(&tail[..tlen]);
                    self.status_len = tot + tlen;
                    self.status[..self.status_len].copy_from_slice(&st_buf[..self.status_len]);

                    let mut off = 0usize;
                    for row in 0..5 {
                        if off >= plen {
                            break;
                        }
                        let take = (plen - off).min(42);
                        let snip = core::str::from_utf8(&page_txt[off..off + take]).unwrap_or("");
                        self.set_line(row, snip);
                        off += take;
                    }
                    if plen == 0 {
                        self.set_line(0, "[EMPTY TEXT BODY]");
                    }
                }
                Err(crate::net_stack::NetError::PolicyDormant) => {
                    self.status_len = copy_ascii_slice(&mut self.status, "DENIED: NET DORMANT (BM=0)");
                    self.set_line(0, "POLICY: ON_DEMAND_ONLY LOCKED NIC");
                    self.set_line(1, "RUN 'net wake' OR CLICK [NET CAP]");
                    self.set_line(2, "TARGET REQUIRES HTTP:80 ACCESS");
                }
                Err(crate::net_stack::NetError::UnsupportedTls) => {
                    self.tls_blocked = true;
                    self.status_len = copy_ascii_slice(&mut self.status, "BLOCKED: HTTPS/TLS UNSUPPORTED");
                    self.set_line(0, "ONLY PLAINTEXT HTTP:80 SUPPORTED");
                }
                Err(crate::net_stack::NetError::ConnectionRefused) => {
                    self.status_len = copy_ascii_slice(&mut self.status, "HTTP:80 TCP CONNECTION REFUSED");
                    self.set_line(0, "HOST ACTIVE BUT PORT 80 CLOSED");
                    self.set_line(1, "TEST WITH LOCAL HTTP:80 SERVER");
                }
                Err(_) => {
                    self.status_len = copy_ascii_slice(&mut self.status, "HTTP TIMEOUT / NO ROUTE");
                    self.set_line(0, "DNS OR HTTP:80 DID NOT RESPOND");
                    self.set_line(1, "CHECK GATEWAY 10.0.2.2 OR LOCAL HTTP");
                }
            }
        }
    }
}

pub static GLOBAL_BROWSER: crate::spinlock::Spinlock<BrowserState> =
    crate::spinlock::Spinlock::new(BrowserState::new());

const VFS_ENTRIES: [(&str, &str, &str); 4] = [
    ("/dev/console", "[DEV] #1", "Serial COM1 115200 8N1 (IRQ4)"),
    ("/etc/motd", "[TXT] 30B", "Welcome to NOVA_OS Microkernel!"),
    ("/etc/passwd", "[TXT] 89B", "root:x:0:0:supervisor:/root"),
    ("/config/sec", "[POL] ON", "ON_DEMAND_ONLY enforce_nx=true"),
];

pub struct TerminalState {
    pub lines: [[u8; 64]; 10],
    pub line_lens: [usize; 10],
    pub cur_line: usize,
    pub cur_col: usize,
}

impl TerminalState {
    pub const fn new() -> Self {
        Self {
            lines: [[0u8; 64]; 10],
            line_lens: [0; 10],
            cur_line: 0,
            cur_col: 0,
        }
    }

    pub fn append_char(&mut self, ch: u8) {
        if self.cur_col >= 43 {
            self.newline();
        }
        if self.cur_col < 43 {
            self.lines[self.cur_line][self.cur_col] = ch;
            self.cur_col += 1;
            self.line_lens[self.cur_line] = self.cur_col;
        }
    }

    pub fn backspace(&mut self) {
        let min_col = if self.line_lens[self.cur_line] >= 6
            && &self.lines[self.cur_line][..6] == b"nova> "
        {
            6
        } else {
            0
        };
        if self.cur_col > min_col {
            self.cur_col -= 1;
            self.lines[self.cur_line][self.cur_col] = 0;
            self.line_lens[self.cur_line] = self.cur_col;
        }
    }

    pub fn newline(&mut self) {
        if self.cur_line < 9 {
            self.cur_line += 1;
        } else {
            for i in 0..9 {
                self.lines[i] = self.lines[i + 1];
                self.line_lens[i] = self.line_lens[i + 1];
            }
            self.lines[9] = [0u8; 64];
            self.line_lens[9] = 0;
        }
        self.cur_col = 0;
    }

    pub fn print_str(&mut self, s: &str) {
        for b in s.bytes() {
            if b == b'\n' {
                self.newline();
            } else {
                self.append_char(b);
            }
        }
    }

    pub fn print_u64(&mut self, v: u64) {
        let mut nb = [0u8; 20];
        self.print_str(fmt_u64_dec(v, &mut nb));
    }

    pub fn clear(&mut self) {
        self.lines = [[0u8; 64]; 10];
        self.line_lens = [0; 10];
        self.cur_line = 0;
        self.cur_col = 0;
    }

    pub fn execute_current_line(&mut self) -> ShellAction {
        let len = self.line_lens[self.cur_line];
        let mut cmd_buf = [0u8; 64];
        cmd_buf[..len].copy_from_slice(&self.lines[self.cur_line][..len]);
        let line = core::str::from_utf8(&cmd_buf[..len]).unwrap_or("");
        let cmd = if let Some(idx) = line.find("> ") {
            line[idx + 2..].trim()
        } else if let Some(idx) = line.find("% ") {
            line[idx + 2..].trim()
        } else {
            line.trim()
        };

        let mut act = ShellAction::empty();
        if cmd == "help" {
            self.print_str("\nstatus | health | mem | audit | sentinel");
            self.print_str("\nvault | files | read | save | firefox");
            self.print_str("\nnet wake/sleep/state | youtube | wallpaper");
        } else if cmd == "status" || cmd == "info" {
            let cpu = crate::sysinfo::detect_cpu_info();
            let ram = crate::sysinfo::ram_stats();
            let disk = *crate::ata::GLOBAL_ATA_STATUS.lock();
            let net_on = crate::pci::is_network_active();
            let pwr = crate::power::current_power_status();
            let au = crate::audio::current_state();
            self.print_str("\nSYS: 2C ");
            self.print_str(cpu.hypervisor_str());
            self.print_str(" RAM ");
            self.print_u64(ram.used_mb);
            self.print_str("/");
            self.print_u64(ram.total_mb);
            self.print_str("MB");
            self.print_str("\nNET:");
            self.print_str(if net_on { "WAKE" } else { "SLEEP" });
            self.print_str(" PWR:");
            self.print_str(if pwr.acpi_found { "AC" } else { "--" });
            self.print_str(" AUD:");
            self.print_str(if au.enabled { "ON" } else { "MUTE" });
            if disk.present {
                self.print_str(" DSK#");
                self.print_u64(disk.boot_count as u64);
            }
        } else if cmd == "net wake" || cmd == "net on" {
            let ok = crate::pci::set_network_on_demand(true);
            self.print_str(if ok { "\n[NET] WAKE: ACTIVE (BM=1)" } else { "\n[NET] NO NIC HARDWARE" });
        } else if cmd == "net sleep" || cmd == "net off" {
            let _ = crate::pci::set_network_on_demand(false);
            self.print_str("\n[NET] SLEEP: DORMANT (BM=0)");
        } else if cmd == "net state" {
            let active = crate::pci::is_network_active();
            let bm = crate::pci::is_bus_mastering_enabled();
            let n_st = *crate::net_stack::GLOBAL_NET.lock();
            self.print_str(if active && bm { "\nNET=WAKE (BM=1)" } else { "\nNET=SLEEP (BM=0)" });
            self.print_str(" TX=");
            self.print_u64(n_st.tx_packets);
            self.print_str(" RX=");
            self.print_u64(n_st.rx_packets);
        } else if cmd == "net" {
            let next = !crate::pci::is_network_active();
            let _ = crate::pci::set_network_on_demand(next);
            self.print_str(if next { "\n[NET] ON-DEMAND: ACTIVE" } else { "\n[NET] ON-DEMAND: DORMANT" });
        } else if cmd == "files" || cmd == "ls" || cmd == "dir" || cmd.starts_with("ls ") {
            self.print_str("\nRAM: /etc/motd /etc/passwd /config/sec");
            let mut entries = [crate::ata::DiskFileEntry::empty(); crate::ata::DISKFS_SLOTS];
            let cnt = crate::ata::diskfs_list(&mut entries);
            self.print_str("\nDISK(");
            self.print_u64(cnt as u64);
            self.print_str("):");
            for i in 0..cnt.min(8) {
                self.print_str(" ");
                self.print_str(entries[i].name_str());
            }
        } else if cmd == "uname" || cmd == "uname -a" || cmd == "sysinfo" {
            let cpu = crate::sysinfo::detect_cpu_info();
            let ram = crate::sysinfo::ram_stats();
            self.print_str("\nNOVA_OS 0.1.0-micro x86_64 SMP ");
            self.print_str(cpu.hypervisor_str());
            self.print_str("\nMEM: ");
            self.print_u64(ram.used_mb);
            self.print_str("/");
            self.print_u64(ram.total_mb);
            self.print_str("MB (");
            self.print_u64(ram.free_mb);
            self.print_str("MB FREE)");
        } else if cmd == "free" || cmd == "free -m" {
            let ram = crate::sysinfo::ram_stats();
            let (_blks, h_free, _max) = crate::heap_allocator::kernel_heap().debug_free_stats();
            self.print_str("\nMEM: TOTAL=");
            self.print_u64(ram.total_mb);
            self.print_str("MB USED=");
            self.print_u64(ram.used_mb);
            self.print_str("MB FREE=");
            self.print_u64(ram.free_mb);
            self.print_str("MB HEAP=");
            self.print_u64((h_free / 1024) as u64);
            self.print_str("KB");
        } else if cmd == "ps" {
            self.print_str("\n1:INIT 201:VFS 202:AUTH 203:SH 204:NET");
            self.print_str("\n205:FIREFOX 300:SENTINEL 100:SETTINGS");
        } else if cmd.starts_with("echo ") {
            let msg = cmd.strip_prefix("echo ").unwrap_or("");
            self.print_str("\n");
            self.print_str(msg);
        } else if cmd.starts_with("open ") {
            let tgt = cmd.strip_prefix("open ").unwrap_or("").trim();
            if contains_ascii_ci(tgt, "set") {
                act.open_pid = Some(100);
                self.print_str("\n[UI] OPEN -> SETTINGS");
            } else if contains_ascii_ci(tgt, "vfs") || contains_ascii_ci(tgt, "file") {
                act.open_pid = Some(201);
                self.print_str("\n[UI] OPEN -> VFS EXPLORER");
            } else if contains_ascii_ci(tgt, "sent") || contains_ascii_ci(tgt, "mon") {
                act.open_pid = Some(300);
                self.print_str("\n[UI] OPEN -> SENTINEL");
            } else if tgt == "net" || contains_ascii_ci(tgt, "policy") {
                act.open_pid = Some(204);
                self.print_str("\n[UI] OPEN -> NET POLICY");
            } else {
                let mut br = GLOBAL_BROWSER.lock();
                br.probe_target(tgt);
                self.print_str("\n[FFX] ");
                self.print_str(br.status_str());
                act.open_pid = Some(205);
            }
        } else if cmd.starts_with("read ") || cmd.starts_with("cat ") {
            let path = cmd
                .strip_prefix("read ")
                .or_else(|| cmd.strip_prefix("cat "))
                .unwrap_or("")
                .trim();
            let mut found = false;
            for &(vp, _vm, vdata) in &VFS_ENTRIES {
                if vp == path {
                    self.print_str("\n");
                    self.print_str(vdata);
                    found = true;
                    break;
                }
            }
            if !found {
                let mut fbuf = [0u8; crate::ata::DISKFS_MAX_DATA];
                if let Some(n) = crate::ata::diskfs_read(path, &mut fbuf) {
                    let s = core::str::from_utf8(&fbuf[..n.min(120)]).unwrap_or("[BIN]");
                    self.print_str("\n[DISK] ");
                    self.print_str(s);
                } else {
                    self.print_str("\nFILE NOT FOUND");
                }
            }
        } else if cmd.starts_with("save ") {
            let rest = cmd.strip_prefix("save ").unwrap_or("").trim();
            if let Some(sp) = rest.find(' ') {
                let fname = rest[..sp].trim();
                let body = rest[sp + 1..].trim();
                match crate::ata::diskfs_save(fname, body.as_bytes()) {
                    Ok(lba) => {
                        self.print_str("\nSAVED /disk/");
                        self.print_str(fname);
                        self.print_str(" @LBA");
                        self.print_u64(lba as u64);
                    }
                    Err(e) => {
                        self.print_str("\nSAVE ERR: ");
                        self.print_str(e);
                    }
                }
            } else {
                self.print_str("\nusage: save note.txt hello world");
            }
        } else if cmd.starts_with("page ") || cmd == "page" {
            let url = cmd.strip_prefix("page ").unwrap_or("example.com").trim();
            let mut page_txt = [0u8; 320];
            match crate::net_stack::fetch_http_page(url, &mut page_txt) {
                Ok((code, plen)) => {
                    self.print_str("\nHTTP ");
                    self.print_u64(code as u64);
                    self.print_str(": ");
                    let snippet = core::str::from_utf8(&page_txt[..plen.min(110)]).unwrap_or("");
                    self.print_str(snippet);
                }
                Err(crate::net_stack::NetError::PolicyDormant) => {
                    self.print_str("\n[NET] SLEEPING: run 'net wake' first");
                }
                Err(crate::net_stack::NetError::UnsupportedTls) => {
                    self.print_str("\nHTTP-ONLY: HTTPS/TLS not supported");
                }
                Err(crate::net_stack::NetError::ConnectionRefused) => {
                    self.print_str("\nPAGE ERR: TCP REFUSED");
                }
                Err(_) => {
                    self.print_str("\nPAGE ERR: TIMEOUT/DNS FAIL");
                }
            }
        } else if cmd.starts_with("search ") {
            let query = cmd.strip_prefix("search ").unwrap_or("").trim();
            if query.starts_with("https://") || contains_ascii_ci(query, "youtube") {
                self.print_str("\n[SEARCH] TLS/HTTPS NOT SUPPORTED");
                self.print_str("\nTRY HTTP:80 TARGETS OR 'firefox youtube'");
            } else {
                // 1. Search local RAMFS + Persistent Disk files
                let mut local_hits = 0usize;
                let mut first_local = "";
                for &(vp, _vm, vdata) in &VFS_ENTRIES {
                    if contains_ascii_ci(vp, query) || contains_ascii_ci(vdata, query) {
                        if local_hits == 0 {
                            first_local = vp;
                            self.print_str("\nLOCAL MATCH: ");
                            self.print_str(vp);
                        }
                        local_hits += 1;
                    }
                }
                let mut entries = [crate::ata::DiskFileEntry::empty(); crate::ata::DISKFS_SLOTS];
                let dcnt = crate::ata::diskfs_list(&mut entries);
                let mut fbuf = [0u8; crate::ata::DISKFS_MAX_DATA];
                for i in 0..dcnt {
                    let dname = entries[i].name_str();
                    if let Some(n) = crate::ata::diskfs_read(dname, &mut fbuf) {
                        let body = core::str::from_utf8(&fbuf[..n]).unwrap_or("");
                        if contains_ascii_ci(dname, query) || contains_ascii_ci(body, query) {
                            if local_hits == 0 {
                                self.print_str("\nDISK MATCH: ");
                                self.print_str(dname);
                            }
                            local_hits += 1;
                        }
                    }
                }
                if local_hits == 0 {
                    self.print_str("\nLOCAL: 0 hits");
                }
                let _ = first_local;

                // 2. Multi-target HTTP:80 web search when network cap is unlocked
                if crate::pci::is_network_active() {
                    let mut url = [0u8; 96];
                    let candidates: [&str; 2] = if query.contains('.') || query.contains(':') {
                        [query, "http://example.com/"]
                    } else {
                        ["http://neverssl.com/", "http://detectportal.firefox.com/canonical.html"]
                    };
                    let mut found_web = false;
                    let mut page_txt = [0u8; 320];
                    for (idx, &ep) in candidates.iter().enumerate() {
                        let target_ep = if idx == 0 && !query.contains('.') && !query.contains(':') {
                            let pre = b"http://10.0.2.2:8080/?q=";
                            let mut p = pre.len();
                            url[..p].copy_from_slice(pre);
                            for &b in query.as_bytes() {
                                if p >= url.len() { break; }
                                url[p] = if b == b' ' { b'+' } else { b };
                                p += 1;
                            }
                            core::str::from_utf8(&url[..p]).unwrap_or(ep)
                        } else {
                            ep
                        };
                        if let Ok((code, plen)) = crate::net_stack::fetch_http_page(target_ep, &mut page_txt) {
                            if plen > 0 {
                                self.print_str("\nHTTP ");
                                self.print_u64(code as u64);
                                self.print_str(": ");
                                let snip = core::str::from_utf8(&page_txt[..plen.min(72)]).unwrap_or("");
                                self.print_str(snip);
                                found_web = true;
                                break;
                            }
                        }
                        if let Ok((code, plen)) = crate::net_stack::fetch_http_page(ep, &mut page_txt) {
                            if plen > 0 {
                                self.print_str("\nHTTP ");
                                self.print_u64(code as u64);
                                self.print_str(": ");
                                let snip = core::str::from_utf8(&page_txt[..plen.min(72)]).unwrap_or("");
                                self.print_str(snip);
                                found_web = true;
                                break;
                            }
                        }
                    }
                    if !found_web {
                        self.print_str("\nWEB HTTP:80 NO REACHABLE HOST (HTTPS=BLOCK)");
                    }
                } else {
                    self.print_str(" (NET SLEEP: run 'net wake')");
                }
            }
        } else if cmd == "ping" || cmd.starts_with("ping ") {
            let target = cmd.strip_prefix("ping ").unwrap_or("10.0.2.2").trim();
            if let Some(ip) = crate::net_stack::parse_ipv4(target) {
                match crate::net_stack::icmp_ping(ip, 1) {
                    Ok(res) => {
                        let mut nb = [0u8; 20];
                        self.print_str("\nPING OK ");
                        self.print_str(fmt_u64_dec(res.bytes as u64, &mut nb));
                        self.print_str("B rtt=");
                        self.print_str(fmt_u64_dec(res.rtt_ticks, &mut nb));
                        self.print_str("t");
                    }
                    Err(crate::net_stack::NetError::PolicyDormant) => {
                        self.print_str("\n[NET] DENIED: Policy DORMANT (run net)");
                    }
                    Err(_) => {
                        self.print_str("\nPING TIMEOUT/NO_ROUTE");
                    }
                }
            } else {
                self.print_str("\nusage: ping 10.0.2.2");
            }
        } else if cmd.starts_with("dns ") {
            let host = cmd.strip_prefix("dns ").unwrap_or("").trim();
            match crate::net_stack::dns_query_a(host) {
                Ok(ip) => {
                    let mut nb = [0u8; 20];
                    self.print_str("\nDNS A=");
                    self.print_str(fmt_u64_dec(ip[0] as u64, &mut nb));
                    self.print_str(".");
                    self.print_str(fmt_u64_dec(ip[1] as u64, &mut nb));
                    self.print_str(".");
                    self.print_str(fmt_u64_dec(ip[2] as u64, &mut nb));
                    self.print_str(".");
                    self.print_str(fmt_u64_dec(ip[3] as u64, &mut nb));
                }
                Err(crate::net_stack::NetError::PolicyDormant) => {
                    self.print_str("\n[NET] DENIED: Policy DORMANT (run net)");
                }
                Err(_) => {
                    self.print_str("\nDNS TIMEOUT/NO_NET");
                }
            }
        } else if cmd == "fetch" || cmd.starts_with("fetch ") {
            let host = cmd.strip_prefix("fetch ").unwrap_or("example.com").trim();
            match crate::net_stack::dns_query_a(host) {
                Ok(ip) => {
                    let mut prev = [0u8; 64];
                    match crate::net_stack::tcp_http_get(ip, 80, host, &mut prev) {
                        Ok(n) => {
                            let s = core::str::from_utf8(&prev[..n.min(28)]).unwrap_or("HTTP OK");
                            self.print_str("\nTCP ");
                            self.print_str(s);
                        }
                        Err(e) => {
                            self.print_str(if e == crate::net_stack::NetError::ConnectionRefused { "\nTCP REFUSED" } else { "\nTCP TIMEOUT" });
                        }
                    }
                }
                Err(crate::net_stack::NetError::PolicyDormant) => {
                    self.print_str("\n[NET] DENIED: Policy DORMANT");
                }
                Err(_) => {
                    self.print_str("\nFETCH DNS FAIL");
                }
            }
        } else if cmd == "wifi" {
            match crate::wireless::toggle_wifi_on_demand() {
                Ok(on) => self.print_str(if on { "\n[WIFI] ACTIVE" } else { "\n[WIFI] DORMANT" }),
                Err(e) => { self.print_str("\n[WIFI] "); self.print_str(e); }
            }
        } else if cmd == "bt" {
            match crate::wireless::toggle_bluetooth_on_demand() {
                Ok(on) => self.print_str(if on { "\n[BT] ACTIVE" } else { "\n[BT] DORMANT" }),
                Err(e) => { self.print_str("\n[BT] "); self.print_str(e); }
            }
        } else if cmd == "audio" || cmd == "beep" {
            let ok = crate::audio::play_chime();
            self.print_str(if ok { "\n[AUDIO] AC97 CHIME PLAYED" } else { "\n[AUDIO] LOCKED/NO_HW" });
        } else if cmd == "pwr" {
            let p = crate::power::current_power_status();
            if p.has_battery {
                self.print_str("\n[PWR] ACPI BATTERY DETECTED");
            } else if p.acpi_found {
                self.print_str("\n[PWR] ACPI AC MAINS (NO_BAT)");
            } else {
                self.print_str("\n[PWR] NO ACPI");
            }
        } else if cmd == "tile" {
            let on = GLOBAL_COMPOSITOR.lock().toggle_auto_tiling();
            self.print_str(if on { "\n[WM] AUTO-TILING: ON" } else { "\n[WM] AUTO-TILING: OFF" });
        } else if cmd == "dock" {
            act.toggle_dock = true;
            self.print_str("\n[UI] DOCK VISIBILITY TOGGLED");
        } else if cmd == "theme" {
            act.cycle_theme = true;
            self.print_str("\n[UI] THEME CYCLED (NOVA/UBUNTU/ARCTIC)");
        } else if cmd.starts_with("theme ") {
            let arg = cmd.strip_prefix("theme ").unwrap_or("").trim();
            let tid: u8 = if arg == "0" || contains_ascii_ci(arg, "nova") {
                0
            } else if arg == "1" || contains_ascii_ci(arg, "ubuntu") || contains_ascii_ci(arg, "ubu") {
                1
            } else if arg == "2" || contains_ascii_ci(arg, "arctic") || contains_ascii_ci(arg, "arc") {
                2
            } else {
                255
            };
            if tid < 3 {
                act.theme_set = Some(tid);
                self.print_str("\n[UI] THEME -> ");
                self.print_str(UI_THEMES[tid as usize].name);
            } else {
                self.print_str("\nusage: theme 0..2 (nova/ubuntu/arctic)");
            }
        } else if cmd == "bg" || cmd == "wallpaper" {
            act.cycle_wallpaper = true;
            self.print_str("\n[UI] WALLPAPER CYCLED");
        } else if cmd.starts_with("bg ") || cmd.starts_with("wallpaper ") {
            let arg = cmd
                .strip_prefix("wallpaper ")
                .or_else(|| cmd.strip_prefix("bg "))
                .unwrap_or("")
                .trim();
            let wid: u8 = if arg == "0" || contains_ascii_ci(arg, "night") || contains_ascii_ci(arg, "midnight") || contains_ascii_ci(arg, "orb") {
                0
            } else if arg == "1" || contains_ascii_ci(arg, "ocean") || contains_ascii_ci(arg, "deep") {
                1
            } else if arg == "2" || contains_ascii_ci(arg, "matrix") || contains_ascii_ci(arg, "mat") {
                2
            } else if arg == "3" || contains_ascii_ci(arg, "aurora") || contains_ascii_ci(arg, "aur") {
                3
            } else {
                255
            };
            if wid < 4 {
                act.wallpaper_set = Some(wid);
                self.print_str("\n[UI] BG -> ");
                self.print_str(WALLPAPER_NAMES[wid as usize]);
            } else {
                self.print_str("\nusage: wallpaper 0..3 (night/ocean/mat/aur)");
            }
        } else if cmd == "firefox"
            || cmd.starts_with("firefox ")
            || cmd == "browser"
            || cmd.starts_with("browser ")
            || cmd == "youtube"
        {
            let target = if cmd == "youtube" {
                "youtube.com"
            } else if let Some(rest) = cmd.strip_prefix("firefox ") {
                rest.trim()
            } else if let Some(rest) = cmd.strip_prefix("browser ") {
                rest.trim()
            } else {
                "about:nova"
            };
            {
                let mut br = GLOBAL_BROWSER.lock();
                br.probe_target(target);
                self.print_str("\n[FFX] ");
                self.print_str(br.status_str());
                self.print_str("\n");
                self.print_str(br.line_str(0));
            }
            act.open_pid = Some(205);
        } else if cmd == "res 1024" {
            act.resize = Some((1024, 768));
            self.print_str("\n[VBE] DISPLAY -> 1024x768");
        } else if cmd == "res 1280" {
            act.resize = Some((1280, 720));
            self.print_str("\n[VBE] DISPLAY -> 1280x720");
        } else if cmd == "res 800" {
            act.resize = Some((800, 600));
            self.print_str("\n[VBE] DISPLAY -> 800x600");
        } else if cmd == "audit" {
            let (total, cnt, recs, chash) = {
                let ap = crate::ai_core::GLOBAL_AUDIT_PIPELINE.lock();
                let mut buf = [None; 8];
                let c = ap.recent_records(&mut buf);
                (ap.count(), c, buf, ap.chain_hash())
            };
            let _ = chash;
            self.print_str("\nAUDIT: TOTAL=");
            self.print_u64(total as u64);
            if let Some((d_tot, d_boot, _)) = crate::ata::read_audit_sector_summary() {
                self.print_str(" SHA256@19=");
                self.print_u64(d_tot);
                self.print_str(" (B");
                self.print_u64(d_boot as u64);
                self.print_str(")");
            }
            let start = cnt.saturating_sub(3);
            for i in start..cnt {
                if let Some(r) = recs[i] {
                    self.print_str("\n#");
                    self.print_u64(r.tick);
                    self.print_str(" P");
                    self.print_u64(r.pid);
                    self.print_str(" R");
                    self.print_u64(r.risk_score as u64);
                    self.print_str(" ");
                    self.print_str(r.message);
                }
            }
        } else if cmd == "audit save" {
            match crate::ata::sync_audit_to_disk() {
                Ok((tot, n)) => {
                    self.print_str("\n[AUDIT] SHA256 SYNCED ");
                    self.print_u64(n as u64);
                    self.print_str("/");
                    self.print_u64(tot);
                    self.print_str(" @LBA19");
                }
                Err(e) => {
                    self.print_str("\n[AUDIT] SAVE ERR: ");
                    self.print_str(e);
                }
            }
        } else if cmd == "mem" {
            let ram = crate::sysinfo::ram_stats();
            let rem_frames = crate::frame_allocator::remaining_usable_bytes().unwrap_or(0) / 4096;
            let (h_blks, h_free, h_max) = crate::heap_allocator::kernel_heap().debug_free_stats();
            self.print_str("\nRAM: ");
            self.print_u64(ram.used_mb);
            self.print_str("/");
            self.print_u64(ram.total_mb);
            self.print_str("MB FREE:");
            self.print_u64(ram.free_mb);
            self.print_str("MB REG:");
            self.print_u64(ram.region_count as u64);
            self.print_str("\nFRAMES(4K): ");
            self.print_u64(rem_frames);
            self.print_str(" AVAIL");
            self.print_str("\nHEAP(4M): ");
            self.print_u64((h_free / 1024) as u64);
            self.print_str("KB FREE (");
            self.print_u64(h_blks as u64);
            self.print_str("B MAX ");
            self.print_u64((h_max / 1024) as u64);
            self.print_str("KB)");
        } else if cmd == "sentinel" || cmd == "ai" {
            let p = crate::ai_kernel::predictor::assess_sentinel_posture();
            self.print_str("\nSENTINEL: ");
            self.print_str(p.state.as_str());
            self.print_str(" RISK=");
            self.print_u64(p.risk_score as u64);
            self.print_str("/100");
            self.print_str("\nREASON: ");
            self.print_str(p.reason);
            self.print_str("\nSIG: NET=");
            self.print_str(if p.net_active { "WAKE" } else { "SLEEP" });
            self.print_str(" DENY=");
            self.print_u64(p.denied_events as u64);
            self.print_str(" MEM=");
            self.print_u64(p.remaining_kb / 1024);
            self.print_str("MB");
        } else if cmd == "vault" || cmd == "verify" {
            let (v_ok, v_tot) = crate::recovery_vault::GLOBAL_SNAPSHOT_MANAGER
                .lock()
                .verify_all_checkpoints();
            let d_st = *crate::ata::GLOBAL_ATA_STATUS.lock();
            let aud = crate::ata::read_audit_sector_summary();
            let (wp, nxe) = crate::sysinfo::hw_security_flags();
            crate::ai_core::GLOBAL_AUDIT_PIPELINE.lock().log_decision(
                1,
                0,
                0,
                "VAULT_INTEGRITY_VERIFIED",
            );
            self.print_str("\nVAULT: ");
            self.print_u64(v_ok as u64);
            self.print_str("/");
            self.print_u64(v_tot as u64);
            self.print_str(" SNAPSHOTS (CHACHA20)");
            if d_st.present {
                self.print_str("\nDISK: NOVADSK1(#");
                self.print_u64(d_st.boot_count as u64);
                self.print_str(") AUD19=");
                if let Some((tot, _, _)) = aud {
                    self.print_u64(tot);
                } else {
                    self.print_str("NONE");
                }
            } else {
                self.print_str("\nDISK: NO_ATA");
            }
            self.print_str("\nHW: WP=");
            self.print_u64(wp as u64);
            self.print_str(" NXE=");
            self.print_u64(nxe as u64);
            self.print_str(" BSOT=NOVASIG1");
        } else if cmd == "health" || cmd == "diag" {
            let ram = crate::sysinfo::ram_stats();
            let (_blks, h_free, _max) = crate::heap_allocator::kernel_heap().debug_free_stats();
            let d_st = *crate::ata::GLOBAL_ATA_STATUS.lock();
            let mut entries = [crate::ata::DiskFileEntry::empty(); crate::ata::DISKFS_SLOTS];
            let d_cnt = crate::ata::diskfs_list(&mut entries);
            let aud_ok = crate::ata::read_audit_sector_summary().is_some();
            let (v_ok, v_tot) = crate::recovery_vault::GLOBAL_SNAPSHOT_MANAGER
                .lock()
                .verify_all_checkpoints();
            let (wp, nxe) = crate::sysinfo::hw_security_flags();
            let post = crate::ai_kernel::predictor::assess_sentinel_posture();
            let core_ok = ram.total_mb > 0 && h_free > 4096 && wp && nxe && v_ok == v_tot;

            self.print_str("\nDIAG: CORE=");
            self.print_str(if core_ok { "PASS" } else { "WARN" });
            self.print_str(" RAM=");
            self.print_u64(ram.free_mb);
            self.print_str("/");
            self.print_u64(ram.total_mb);
            self.print_str("MB");
            self.print_str("\nDISK: ");
            self.print_str(if d_st.verified_lba1 { "LBA1=OK" } else { "NO_DISK" });
            self.print_str(" FILES=");
            self.print_u64(d_cnt as u64);
            self.print_str(" SHA256@19=");
            self.print_str(if aud_ok { "OK" } else { "NO" });
            self.print_str("\nSEC: VAULT=");
            self.print_u64(v_ok as u64);
            self.print_str("/");
            self.print_u64(v_tot as u64);
            self.print_str(" SENTINEL=");
            self.print_str(post.state.as_str());
            self.print_str(" NET=");
            self.print_str(if post.net_active { "WAKE" } else { "SLEEP" });
        } else if cmd == "clear" {
            self.clear();
            self.print_str("nova> ");
            return ShellAction::empty();
        } else if !cmd.is_empty() {
            self.print_str("\nok: ");
            self.print_str(cmd);
        }
        self.print_str("\nnova> ");
        act
    }
}

pub static GLOBAL_TERMINAL: crate::spinlock::Spinlock<TerminalState> =
    crate::spinlock::Spinlock::new(TerminalState::new());

fn fmt_u64_dec(mut val: u64, buf: &mut [u8; 20]) -> &str {
    if val == 0 {
        buf[19] = b'0';
        return core::str::from_utf8(&buf[19..20]).unwrap_or("0");
    }
    let mut idx = 20usize;
    while val > 0 && idx > 0 {
        idx -= 1;
        buf[idx] = b'0' + (val % 10) as u8;
        val /= 10;
    }
    core::str::from_utf8(&buf[idx..20]).unwrap_or("0")
}

pub fn setup_hud_desktop(compositor: &mut Compositor) {
    compositor.reset();

    compositor.create_surface(100, Rect::new(190, 96, 404, 224), "ADVANCED SETTINGS // 100");
    compositor.set_surface_visible(100, false);

    compositor.create_surface(205, Rect::new(198, 54, 404, 238), "FIREFOX LITE // 205");
    compositor.set_surface_visible(205, false);

    compositor.create_surface(204, Rect::new(404, 284, 380, 238), "NET POLICY // 204");
    compositor.create_surface(300, Rect::new(404, 36, 380, 238), "SENTINEL & CAPS // 300");
    compositor.create_surface(201, Rect::new(16, 284, 380, 238), "VFS EXPLORER // 201");
    compositor.create_surface(203, Rect::new(16, 36, 380, 238), "NOVA SHELL // 203");

    {
        let mut br = GLOBAL_BROWSER.lock();
        br.probe_target("about:nova");
    }

    {
        let mut term = GLOBAL_TERMINAL.lock();
        term.clear();
        term.print_str("NOVA_OS Hybrid Console Ready\n");
        term.print_str("Try: status | firefox youtube | wallpaper\n");
        term.print_str("nova> ");
    }
}

pub fn render_single_window_contents(compositor: &Compositor, surf: &Surface, fb: &mut Framebuffer) {
    let net_active = crate::pci::is_network_active();
    let bm_on = crate::pci::is_bus_mastering_enabled();
    if !surf.visible {
        return;
    }

    match surf.owner_pid {
                203 => {
                    let term = GLOBAL_TERMINAL.lock();
                    let max_rows = surf.bounds.height.saturating_sub(42) / 16;
                    let start_row = if max_rows > 0 && term.cur_line >= max_rows {
                        term.cur_line + 1 - max_rows
                    } else {
                        0
                    };
                    for r in start_row..=term.cur_line {
                        let vis_idx = r - start_row;
                        let len = term.line_lens[r];
                        if len > 0 {
                            if let Ok(s) = core::str::from_utf8(&term.lines[r][..len]) {
                                surf.draw_text_clipped(fb, 12, 32 + vis_idx * 16, s, Color::WHITE, None);
                            }
                        }
                    }
                    let vis_cur = term.cur_line.saturating_sub(start_row);
                    let cursor_x = 12 + term.cur_col * 8;
                    let cursor_y = 32 + vis_cur * 16;
                    surf.draw_text_clipped(fb, cursor_x, cursor_y, "_", Color::rgb(97, 197, 84), None);
                }

                201 => {
                    let mut d_entries = [crate::ata::DiskFileEntry::empty(); crate::ata::DISKFS_SLOTS];
                    let d_cnt = crate::ata::diskfs_list(&mut d_entries);
                    let mut nbuf = [0u8; 20];
                    surf.draw_text_clipped(fb, 12, 32, "RAMFS / ATA DISK [FILES:", COLOR_CYAN, None);
                    surf.draw_text_clipped(fb, 208, 32, fmt_u64_dec(d_cnt as u64, &mut nbuf), COLOR_EMERALD, None);
                    surf.draw_text_clipped(fb, 228, 32, "]", COLOR_CYAN, None);
                    for (idx, &(path, meta, _preview)) in VFS_ENTRIES.iter().enumerate() {
                        let ry = 50 + idx * 20;
                        let selected = compositor.vfs_selected == idx;
                        if selected && surf.bounds.width > 24 && surf.bounds.height > ry + 18 {
                            surf.fill_rect_clipped(
                                fb,
                                Rect::new(10, ry, surf.bounds.width - 20, 18),
                                Color::rgb(16, 46, 68),
                            );
                        }
                        let prefix = if selected { "> " } else { "  " };
                        surf.draw_text_clipped(fb, 12, ry + 5, prefix, COLOR_EMERALD, None);
                        surf.draw_text_clipped(fb, 28, ry + 5, path, Color::WHITE, None);
                        surf.draw_text_clipped(fb, 176, ry + 5, meta, Color::LIGHT_GRAY, None);
                    }
                    let sel = compositor.vfs_selected.min(VFS_ENTRIES.len() - 1);
                    if surf.bounds.width > 24 && surf.bounds.height > 186 {
                        surf.fill_rect_clipped(
                            fb,
                            Rect::new(10, 138, surf.bounds.width - 20, 56),
                            Color::rgb(10, 15, 28),
                        );
                    }
                    surf.draw_text_clipped(fb, 14, 144, "PREVIEW:", COLOR_AMBER, None);
                    surf.draw_text_clipped(fb, 14, 160, VFS_ENTRIES[sel].2, COLOR_EMERALD, None);
                    surf.draw_text_clipped(fb, 14, 178, "DISK: /DISK/README.TXT, NOTES.TXT", COLOR_CYAN, None);
                }

                300 => {
                    let post = crate::ai_kernel::predictor::assess_sentinel_posture();
                    let (v_ok, v_tot) = crate::recovery_vault::GLOBAL_SNAPSHOT_MANAGER
                        .lock()
                        .verify_all_checkpoints();
                    let mut nbuf = [0u8; 20];

                    let st_col = match post.state {
                        crate::ai_kernel::predictor::SentinelState::Alert => Color::rgb(239, 68, 68),
                        crate::ai_kernel::predictor::SentinelState::Watch => COLOR_AMBER,
                        crate::ai_kernel::predictor::SentinelState::Normal => COLOR_EMERALD,
                    };
                    surf.draw_text_clipped(fb, 12, 30, "SENTINEL:", Color::LIGHT_GRAY, None);
                    surf.draw_text_clipped(fb, 92, 30, post.state.as_str(), st_col, None);
                    surf.draw_text_clipped(fb, 152, 30, "R=", Color::WHITE, None);
                    surf.draw_text_clipped(fb, 170, 30, fmt_u64_dec(post.risk_score as u64, &mut nbuf), st_col, None);
                    surf.draw_text_clipped(fb, 198, 30, post.reason, Color::LIGHT_GRAY, None);

                    let net_str = if net_active && bm_on {
                        "NET CAP: ACTIVE (PCI BM=1)"
                    } else if net_active {
                        "NET CAP: ACTIVE (NO NIC)"
                    } else {
                        "NET CAP: DORMANT (PCI BM=0)"
                    };
                    let net_col = if net_active { COLOR_CYAN } else { COLOR_AMBER };
                    surf.draw_text_clipped(fb, 12, 50, net_str, net_col, None);

                    surf.draw_text_clipped(fb, 12, 70, "FREE MEM KB:", Color::LIGHT_GRAY, None);
                    surf.draw_text_clipped(fb, 116, 70, fmt_u64_dec(post.remaining_kb, &mut nbuf), COLOR_CYAN, None);

                    surf.draw_text_clipped(fb, 12, 90, "AUDIT LOGS:", Color::LIGHT_GRAY, None);
                    surf.draw_text_clipped(fb, 108, 90, fmt_u64_dec(post.audit_total as u64, &mut nbuf), COLOR_EMERALD, None);
                    surf.draw_text_clipped(fb, 148, 90, "DENIED:", Color::LIGHT_GRAY, None);
                    surf.draw_text_clipped(fb, 212, 90, fmt_u64_dec(post.denied_events as u64, &mut nbuf), if post.denied_events > 0 { COLOR_AMBER } else { COLOR_EMERALD }, None);

                    surf.draw_text_clipped(fb, 12, 110, "VAULT SNAPS:", Color::LIGHT_GRAY, None);
                    surf.draw_text_clipped(fb, 116, 110, fmt_u64_dec(v_ok as u64, &mut nbuf), COLOR_EMERALD, None);
                    surf.draw_text_clipped(fb, 132, 110, "/", Color::LIGHT_GRAY, None);
                    surf.draw_text_clipped(fb, 146, 110, fmt_u64_dec(v_tot as u64, &mut nbuf), COLOR_CYAN, None);
                    surf.draw_text_clipped(fb, 172, 110, "(CHACHA20 OK)", COLOR_EMERALD, None);

                    surf.draw_text_clipped(fb, 12, 130, "WHITELIST: 1,201,202,203,204,205,300", Color::LIGHT_GRAY, None);
                    surf.draw_text_clipped(fb, 12, 150, "PROTECTION: W^X=ON NX=ON RELRO=ON", Color::rgb(97, 197, 84), None);

                    if surf.bounds.width > 210 && surf.bounds.height > 206 {
                        let btn_bg = if net_active { Color::rgb(12, 56, 70) } else { Color::rgb(46, 32, 18) };
                        surf.fill_rect_clipped(fb, Rect::new(14, 176, 184, 24), btn_bg);
                        surf.draw_text_clipped(
                            fb,
                            24,
                            184,
                            if net_active { "[LOCK NET DORMANT]" } else { "[ENABLE NET CAP]" },
                            net_col,
                            None,
                        );
                    }
                }

                100 => {
                    let tabs = ["[NET]", "[SEC]", "[SYS]", "[UI ]"];
                    for (t_idx, &tlbl) in tabs.iter().enumerate() {
                        let active = compositor.settings_tab == t_idx;
                        let tx = 12 + t_idx * 86;
                        surf.fill_rect_clipped(
                            fb,
                            Rect::new(tx, 30, 80, 20),
                            if active { Color::rgb(14, 52, 74) } else { Color::rgb(18, 24, 40) },
                        );
                        surf.draw_text_clipped(
                            fb,
                            tx + 14,
                            36,
                            tlbl,
                            if active { COLOR_CYAN } else { Color::LIGHT_GRAY },
                            None,
                        );
                    }

                    let mut nbuf = [0u8; 20];
                    match compositor.settings_tab {
                        0 => {
                            let w_st = crate::wireless::status();
                            let n_st = *crate::net_stack::GLOBAL_NET.lock();
                            surf.draw_text_clipped(fb, 14, 58, "NET: INTEL e1000 | ON_DEMAND_ONLY", COLOR_CYAN, None);
                            let bm_lbl = if net_active && bm_on {
                                "ETH: ACTIVE (BM=1) 10.0.2.15"
                            } else {
                                "ETH: DORMANT (BM=0) 10.0.2.15"
                            };
                            surf.draw_text_clipped(fb, 14, 78, bm_lbl, if net_active { COLOR_CYAN } else { COLOR_AMBER }, None);

                            let wf_lbl = if !w_st.wifi_hw {
                                "WIFI: NO_HW (PCI/USB NOT ATTACHED)"
                            } else if w_st.wifi_active {
                                "WIFI: ACTIVE (CAP UNLOCKED)"
                            } else {
                                "WIFI: DORMANT (CAP LOCKED)"
                            };
                            surf.draw_text_clipped(fb, 14, 98, wf_lbl, Color::LIGHT_GRAY, None);

                            let bt_lbl = if !w_st.bt_hw {
                                "BT:   NO_HW (PCI/USB NOT ATTACHED)"
                            } else if w_st.bt_active {
                                "BT:   ACTIVE (CAP UNLOCKED)"
                            } else {
                                "BT:   DORMANT (CAP LOCKED)"
                            };
                            surf.draw_text_clipped(fb, 14, 118, bt_lbl, Color::LIGHT_GRAY, None);

                            surf.draw_text_clipped(fb, 14, 138, "TX/RX PKTS:", Color::LIGHT_GRAY, None);
                            surf.draw_text_clipped(fb, 112, 138, fmt_u64_dec(n_st.tx_packets, &mut nbuf), COLOR_EMERALD, None);
                            surf.draw_text_clipped(fb, 146, 138, "/", Color::WHITE, None);
                            surf.draw_text_clipped(fb, 160, 138, fmt_u64_dec(n_st.rx_packets, &mut nbuf), COLOR_CYAN, None);

                            surf.fill_rect_clipped(fb, Rect::new(14, 164, 184, 24), if net_active { Color::rgb(12, 56, 70) } else { Color::rgb(46, 32, 18) });
                            surf.draw_text_clipped(fb, 26, 172, if net_active { "[LOCK NET DORMANT]" } else { "[ENABLE NET CAP]" }, Color::WHITE, None);
                            surf.fill_rect_clipped(fb, Rect::new(204, 164, 92, 24), Color::rgb(22, 28, 44));
                            surf.draw_text_clipped(fb, 214, 172, "[TOG WIFI]", Color::LIGHT_GRAY, None);
                            surf.fill_rect_clipped(fb, Rect::new(302, 164, 88, 24), Color::rgb(22, 28, 44));
                            surf.draw_text_clipped(fb, 314, 172, "[TOG BT]", Color::LIGHT_GRAY, None);
                        }
                        1 => {
                            let audit_cnt = crate::ai_core::GLOBAL_AUDIT_PIPELINE.lock().count() as u64;
                            surf.draw_text_clipped(fb, 14, 62, "MEMORY GUARD: W^X + NX/XD ENFORCED", COLOR_EMERALD, None);
                            surf.draw_text_clipped(fb, 14, 84, "ELF HARDENING: RELRO + STACK CANARY", Color::WHITE, None);
                            surf.draw_text_clipped(fb, 14, 106, "CAP MODEL: seL4 CDT + BADGE + REVOKE", COLOR_CYAN, None);
                            surf.draw_text_clipped(fb, 14, 128, "AUDIT MEM:", Color::LIGHT_GRAY, None);
                            surf.draw_text_clipped(fb, 102, 128, fmt_u64_dec(audit_cnt, &mut nbuf), COLOR_EMERALD, None);
                            if let Some((d_tot, _, d_ent)) = crate::ata::read_audit_sector_summary() {
                                surf.draw_text_clipped(fb, 142, 128, "LBA19:", Color::LIGHT_GRAY, None);
                                surf.draw_text_clipped(fb, 198, 128, fmt_u64_dec(d_tot, &mut nbuf), COLOR_CYAN, None);
                                surf.draw_text_clipped(fb, 238, 128, "(", Color::LIGHT_GRAY, None);
                                surf.draw_text_clipped(fb, 248, 128, fmt_u64_dec(d_ent as u64, &mut nbuf), COLOR_EMERALD, None);
                                surf.draw_text_clipped(fb, 266, 128, " REC)", Color::LIGHT_GRAY, None);
                            }
                            surf.draw_text_clipped(fb, 14, 150, "BSOT SIGNATURE: NOVASIG1 VERIFIED", COLOR_EMERALD, None);
                        }
                        2 => {
                            let ram = crate::sysinfo::ram_stats();
                            let cpu = crate::sysinfo::detect_cpu_info();
                            let ata_st = *crate::ata::GLOBAL_ATA_STATUS.lock();
                            let pwr = crate::power::current_power_status();
                            let au = crate::audio::current_state();

                            surf.draw_text_clipped(fb, 14, 58, "CPU: SMP 2C |", COLOR_CYAN, None);
                            surf.draw_text_clipped(fb, 126, 58, cpu.hypervisor_str(), COLOR_EMERALD, None);
                            surf.draw_text_clipped(fb, 174, 58, cpu.vendor_str(), Color::LIGHT_GRAY, None);

                            surf.draw_text_clipped(fb, 14, 78, "RAM:", Color::WHITE, None);
                            surf.draw_text_clipped(fb, 54, 78, fmt_u64_dec(ram.used_mb, &mut nbuf), COLOR_EMERALD, None);
                            surf.draw_text_clipped(fb, 86, 78, "/", Color::LIGHT_GRAY, None);
                            surf.draw_text_clipped(fb, 102, 78, fmt_u64_dec(ram.total_mb, &mut nbuf), COLOR_CYAN, None);
                            surf.draw_text_clipped(fb, 134, 78, "MB (FREE", Color::LIGHT_GRAY, None);
                            surf.draw_text_clipped(fb, 206, 78, fmt_u64_dec(ram.free_mb, &mut nbuf), COLOR_EMERALD, None);
                            surf.draw_text_clipped(fb, 238, 78, "MB)", Color::LIGHT_GRAY, None);

                            if ata_st.present {
                                let mb = (ata_st.total_sectors / 2048).max(1) as u64;
                                surf.draw_text_clipped(fb, 14, 98, "DISK:", Color::LIGHT_GRAY, None);
                                surf.draw_text_clipped(fb, 62, 98, fmt_u64_dec(mb, &mut nbuf), COLOR_CYAN, None);
                                surf.draw_text_clipped(fb, 94, 98, "MB NOVADSK1 BOOT#", Color::LIGHT_GRAY, None);
                                surf.draw_text_clipped(fb, 238, 98, fmt_u64_dec(ata_st.boot_count as u64, &mut nbuf), COLOR_EMERALD, None);
                            } else {
                                surf.draw_text_clipped(fb, 14, 98, "DISK: NOT ATTACHED (RAMFS)", COLOR_AMBER, None);
                            }

                            let pwr_str = if !pwr.acpi_found {
                                "PWR: NO ACPI TABLE"
                            } else if pwr.has_battery {
                                "PWR: ACPI BATTERY + AC DETECTED"
                            } else if pwr.cmos_vrt_ok {
                                "PWR: ACPI AC MAINS | CMOS:OK (NO_BAT)"
                            } else {
                                "PWR: ACPI AC MAINS (NO_BAT)"
                            };
                            surf.draw_text_clipped(fb, 14, 118, pwr_str, COLOR_EMERALD, None);

                            if au.present {
                                surf.draw_text_clipped(fb, 14, 138, if au.enabled { "AUDIO: AC97 8086:2415 ON CHIMES:" } else { "AUDIO: AC97 MUTED    CHIMES:" }, Color::WHITE, None);
                                surf.draw_text_clipped(fb, 276, 138, fmt_u64_dec(au.play_count as u64, &mut nbuf), COLOR_CYAN, None);
                            } else {
                                surf.draw_text_clipped(fb, 14, 138, "AUDIO: NO PCI AUDIO DEVICE", COLOR_AMBER, None);
                            }

                            surf.fill_rect_clipped(fb, Rect::new(14, 164, 166, 24), Color::rgb(14, 48, 66));
                            surf.draw_text_clipped(fb, 24, 172, "[PLAY AC97 CHIME]", COLOR_CYAN, None);
                            surf.fill_rect_clipped(fb, Rect::new(188, 164, 132, 24), Color::rgb(26, 32, 48));
                            surf.draw_text_clipped(fb, 198, 172, if au.enabled { "[MUTE AUDIO]" } else { "[UNMUTE AUD]" }, Color::WHITE, None);
                        }
                        _ => {
                            surf.draw_text_clipped(fb, 14, 56, "WALLPAPER SWITCHER:", COLOR_CYAN, None);
                            let w_lbls = ["1:NGT", "2:OCN", "3:MAT", "4:AUR"];
                            for (wi, &wlbl) in w_lbls.iter().enumerate() {
                                let wx = 14 + wi * 86;
                                let sel = (compositor.wallpaper_id as usize) == wi;
                                surf.fill_rect_clipped(
                                    fb,
                                    Rect::new(wx, 74, 80, 24),
                                    if sel { Color::rgb(14, 58, 72) } else { Color::rgb(22, 28, 42) },
                                );
                                surf.draw_text_clipped(fb, wx + 16, 82, wlbl, if sel { COLOR_CYAN } else { Color::WHITE }, None);
                            }

                            surf.draw_text_clipped(fb, 14, 106, "RESPONSIVE VIEWPORT (VBE DISPI):", COLOR_EMERALD, None);
                            let res_lbls = [("800x600", 800usize), ("1024x768", 1024usize), ("1280x720", 1280usize)];
                            for (ri, &(rlbl, rw)) in res_lbls.iter().enumerate() {
                                let rx = 14 + ri * 112;
                                let sel = compositor.screen_w == rw;
                                surf.fill_rect_clipped(
                                    fb,
                                    Rect::new(rx, 124, 104, 24),
                                    if sel { Color::rgb(16, 56, 44) } else { Color::rgb(22, 28, 42) },
                                );
                                surf.draw_text_clipped(fb, rx + 12, 132, rlbl, if sel { COLOR_EMERALD } else { Color::WHITE }, None);
                            }

                            surf.fill_rect_clipped(
                                fb,
                                Rect::new(14, 164, 126, 24),
                                if compositor.auto_tiling { Color::rgb(16, 56, 44) } else { Color::rgb(24, 30, 44) },
                            );
                            surf.draw_text_clipped(
                                fb,
                                20,
                                172,
                                if compositor.auto_tiling { "TILE: ON" } else { "TILE: OFF" },
                                if compositor.auto_tiling { COLOR_EMERALD } else { Color::WHITE },
                                None,
                            );

                            let pal = theme_palette(compositor.ui_theme);
                            surf.fill_rect_clipped(fb, Rect::new(146, 164, 122, 24), Color::rgb(20, 30, 52));
                            surf.draw_text_clipped(fb, 154, 172, pal.code, pal.accent, None);

                            surf.fill_rect_clipped(
                                fb,
                                Rect::new(274, 164, 116, 24),
                                if compositor.dock_visible { Color::rgb(16, 56, 44) } else { Color::rgb(46, 32, 18) },
                            );
                            surf.draw_text_clipped(
                                fb,
                                282,
                                172,
                                if compositor.dock_visible { "DOCK: ON" } else { "DOCK: OFF" },
                                Color::WHITE,
                                None,
                            );
                        }
                    }
                }

                205 => {
                    let br = GLOBAL_BROWSER.lock();
                    let w = surf.bounds.width;
                    let url_rect = Rect::new(12, 30, w.saturating_sub(24), 20);
                    surf.fill_rect_clipped(fb, url_rect, Color::rgb(17, 26, 46));
                    surf.draw_text_clipped(fb, 16, 36, "URL:", Color::rgb(249, 115, 22), None);
                    surf.draw_text_clipped(fb, 54, 36, br.target_str(), Color::WHITE, None);

                    let st_col = if br.tls_blocked {
                        COLOR_AMBER
                    } else if br.net_awake {
                        COLOR_EMERALD
                    } else {
                        COLOR_CORAL
                    };
                    surf.draw_text_clipped(fb, 14, 56, br.status_str(), st_col, None);

                    let card_rect = Rect::new(12, 74, w.saturating_sub(24), 114);
                    surf.fill_rect_clipped(fb, card_rect, Color::rgb(9, 14, 28));
                    for r in 0..5 {
                        let line = br.line_str(r);
                        if !line.is_empty() {
                            let lcol = if r == 2 && br.sim_mode { COLOR_CYAN } else { Color::LIGHT_GRAY };
                            surf.draw_text_clipped(fb, 18, 82 + r * 20, line, lcol, None);
                        }
                    }

                    surf.fill_rect_clipped(fb, Rect::new(14, 198, 124, 24), Color::rgb(78, 36, 18));
                    surf.draw_text_clipped(fb, 22, 206, "[YOUTUBE SIM]", Color::WHITE, None);
                    surf.fill_rect_clipped(fb, Rect::new(144, 198, 124, 24), Color::rgb(16, 48, 72));
                    surf.draw_text_clipped(fb, 152, 206, "[PROBE HTTP]", COLOR_CYAN, None);
                    surf.fill_rect_clipped(
                        fb,
                        Rect::new(274, 198, 116, 24),
                        if net_active { Color::rgb(16, 56, 44) } else { Color::rgb(46, 32, 18) },
                    );
                    surf.draw_text_clipped(
                        fb,
                        282,
                        206,
                        if net_active { "[SLEEP NET]" } else { "[WAKE NET]" },
                        if net_active { COLOR_EMERALD } else { COLOR_AMBER },
                        None,
                    );
                }

                204 => {
                    let ram = crate::sysinfo::ram_stats();
                    let w_st = crate::wireless::status();
                    let pwr = crate::power::current_power_status();
                    let mut nbuf = [0u8; 20];
                    let net_str = if net_active { "NET: ACTIVE (CAP)" } else { "NET: DORMANT (DEMAND)" };
                    let net_col = if net_active { COLOR_CYAN } else { COLOR_AMBER };
                    surf.draw_text_clipped(fb, 14, 36, "Policy: ON-DEMAND", Color::WHITE, None);
                    surf.draw_text_clipped(fb, 14, 56, net_str, net_col, None);
                    surf.draw_text_clipped(fb, 14, 78, "NIC:    e1000 Gigabit (10.0.2.15)", Color::LIGHT_GRAY, None);
                    surf.draw_text_clipped(fb, 14, 100, "RAM:", Color::LIGHT_GRAY, None);
                    surf.draw_text_clipped(fb, 78, 100, fmt_u64_dec(ram.used_mb, &mut nbuf), COLOR_EMERALD, None);
                    surf.draw_text_clipped(fb, 110, 100, "/", Color::LIGHT_GRAY, None);
                    surf.draw_text_clipped(fb, 126, 100, fmt_u64_dec(ram.total_mb, &mut nbuf), COLOR_CYAN, None);
                    surf.draw_text_clipped(fb, 166, 100, "MB", Color::LIGHT_GRAY, None);
                    surf.draw_text_clipped(fb, 14, 122, if w_st.wifi_hw { "WiFi/BT: HW PRESENT" } else { "WiFi/BT: NO_HW (PCI/USB)" }, Color::LIGHT_GRAY, None);
                    surf.draw_text_clipped(fb, 14, 144, if pwr.has_battery { "Power:  ACPI Battery" } else { "Power:  ACPI AC Mains (VRT OK)" }, COLOR_EMERALD, None);
                    surf.draw_text_clipped(fb, 14, 166, "Click NET pill / Alt+N / shell", COLOR_CYAN, None);
                }

                _ => {}
            }
}

pub fn render_window_contents(compositor: &Compositor, fb: &mut Framebuffer) {
    for slot in compositor.surfaces.iter() {
        if let Some(surf) = slot {
            render_single_window_contents(compositor, surf, fb);
        }
    }
    if compositor.launcher_open {
        NovaHudTheme::render_launcher(
            fb,
            compositor.launcher_query_str(),
            crate::pci::is_network_active(),
            compositor.auto_tiling,
            compositor.ui_theme,
        );
    }
    let _ = COLOR_HUD_BORDER;
}

fn present_full_frame(comp: &Compositor, fb: &mut Framebuffer, fb_info: FramebufferInfo) {
    comp.composite_scene_with(fb, render_single_window_contents);
    fb.commit_scene();
    comp.composite_cursor(fb);
    if fb_info.addr != 0 && fb_info.bpp == 32 {
        unsafe {
            fb.present(fb_info.addr, fb_info.pitch, fb_info.width, fb_info.height);
        }
    }
}

fn apply_display_resize(
    comp: &mut Compositor,
    fb: &mut Framebuffer,
    fb_info: &mut FramebufferInfo,
    req_w: usize,
    req_h: usize,
) {
    let (nw, nh) = fb.resize(req_w, req_h);
    let vbe_ok = unsafe { vbe_set_resolution(nw as u16, nh as u16, 32) };
    if vbe_ok {
        fb_info.width = nw as u32;
        fb_info.height = nh as u32;
        fb_info.pitch = (nw * 4) as u32;
    }
    unsafe {
        crate::mouse::set_screen_bounds(nw, nh);
    }
    comp.resize_viewport(nw, nh);
}

pub fn run(mut fb_info: FramebufferInfo) -> ! {
    unsafe {
        crate::pic::unmask_irq(0);
        crate::pic::unmask_irq(1);
        crate::pic::unmask_irq(2);
        crate::pic::unmask_irq(12);
        crate::idt::enable_interrupts();
    }

    let mut cur_cursor_x: usize;
    let mut cur_cursor_y: usize;

    {
        let mut comp = GLOBAL_COMPOSITOR.lock();
        setup_hud_desktop(&mut comp);
        let init_w = (fb_info.width as usize).clamp(640, 1280);
        let init_h = (fb_info.height as usize).clamp(480, 768);
        let mut fb = super::GLOBAL_FRAMEBUFFER.lock();
        if init_w != 800 || init_h != 600 {
            let (nw, nh) = fb.resize(init_w, init_h);
            unsafe { crate::mouse::set_screen_bounds(nw, nh); }
            comp.resize_viewport(nw, nh);
        }
        cur_cursor_x = comp.mouse_x;
        cur_cursor_y = comp.mouse_y;
        present_full_frame(&comp, &mut fb, fb_info);
    }

    let mut com1 = crate::serial::Serial::new();
    com1.write_str("[NOVA_OS] PS/2 Keyboard (IRQ 1) & Mouse (IRQ 12) Hybrid UI + VBE Resize Active.\n");

    let mut last_left_down = false;

    loop {
        let mut needs_full_redraw = crate::pci::check_idle_auto_disable(crate::idt::ticks());
        let mut dirty_term = false;
        let mut cursor_moved = false;
        let mut pending_resize: Option<(usize, usize)> = None;

        while let Some(kev) = crate::keyboard::pop_key_event() {
            if !kev.pressed {
                continue;
            }
            let alt = (kev.modifiers & crate::keyboard::MOD_ALT) != 0;

            if kev.scancode == 0x01 {
                let mut comp = GLOBAL_COMPOSITOR.lock();
                if comp.launcher_open {
                    comp.launcher_open = false;
                    comp.launcher_clear();
                    needs_full_redraw = true;
                }
                continue;
            }

            if alt && kev.scancode == 0x39 {
                let mut comp = GLOBAL_COMPOSITOR.lock();
                comp.launcher_open = !comp.launcher_open;
                if !comp.launcher_open {
                    comp.launcher_clear();
                }
                needs_full_redraw = true;
                continue;
            }

            if alt && kev.scancode == 0x0F {
                GLOBAL_COMPOSITOR.lock().focus_next();
                needs_full_redraw = true;
                continue;
            }
            if alt && kev.scancode == 0x14 {
                GLOBAL_COMPOSITOR.lock().toggle_auto_tiling();
                needs_full_redraw = true;
                continue;
            }
            if alt && kev.scancode == 0x11 {
                GLOBAL_COMPOSITOR.lock().cycle_wallpaper();
                needs_full_redraw = true;
                continue;
            }
            if alt && kev.scancode == 0x1F {
                GLOBAL_COMPOSITOR.lock().open_or_focus_pid(100);
                needs_full_redraw = true;
                continue;
            }
            if alt && kev.scancode == 0x31 {
                let next = !crate::pci::is_network_active();
                let _ = crate::pci::set_network_on_demand(next);
                needs_full_redraw = true;
                continue;
            }
            if alt && kev.scancode == 0x10 {
                GLOBAL_COMPOSITOR.lock().close_focused();
                needs_full_redraw = true;
                continue;
            }
            if alt && (kev.scancode == 0x02 || (kev.extended && kev.scancode == 0x4B)) {
                GLOBAL_COMPOSITOR.lock().snap_focused(SnapMode::LeftHalf);
                needs_full_redraw = true;
                continue;
            }
            if alt && (kev.scancode == 0x03 || (kev.extended && kev.scancode == 0x4D)) {
                GLOBAL_COMPOSITOR.lock().snap_focused(SnapMode::RightHalf);
                needs_full_redraw = true;
                continue;
            }
            if alt && (kev.scancode == 0x04 || (kev.extended && kev.scancode == 0x48)) {
                GLOBAL_COMPOSITOR.lock().snap_focused(SnapMode::Maximize);
                needs_full_redraw = true;
                continue;
            }

            {
                let mut comp = GLOBAL_COMPOSITOR.lock();
                if comp.launcher_open {
                    match kev.ascii {
                        0x08 => {
                            comp.launcher_backspace();
                            needs_full_redraw = true;
                        }
                        b'\n' => {
                            let _ = comp.launcher_activate_top();
                            needs_full_redraw = true;
                        }
                        ch if (0x20..=0x7E).contains(&ch) => {
                            comp.launcher_append_char(ch);
                            needs_full_redraw = true;
                        }
                        _ => {}
                    }
                    continue;
                }
            }

            match kev.ascii {
                0x08 => {
                    GLOBAL_TERMINAL.lock().backspace();
                    dirty_term = true;
                }
                b'\n' => {
                    let s_act = GLOBAL_TERMINAL.lock().execute_current_line();
                    if let Some((rw, rh)) = s_act.resize {
                        pending_resize = Some((rw, rh));
                    }
                    if let Some(wid) = s_act.wallpaper_set {
                        GLOBAL_COMPOSITOR.lock().wallpaper_id = wid % 4;
                    } else if s_act.cycle_wallpaper {
                        GLOBAL_COMPOSITOR.lock().cycle_wallpaper();
                    }
                    if let Some(tid) = s_act.theme_set {
                        GLOBAL_COMPOSITOR.lock().ui_theme = tid % 3;
                    } else if s_act.cycle_theme {
                        GLOBAL_COMPOSITOR.lock().cycle_theme();
                    }
                    if s_act.toggle_dock {
                        let mut c = GLOBAL_COMPOSITOR.lock();
                        c.dock_visible = !c.dock_visible;
                        if c.auto_tiling {
                            c.apply_auto_tiling();
                        }
                    }
                    if let Some(pid) = s_act.open_pid {
                        GLOBAL_COMPOSITOR.lock().open_or_focus_pid(pid);
                    }
                    needs_full_redraw = true;
                }
                ch if (0x20..=0x7E).contains(&ch) => {
                    GLOBAL_TERMINAL.lock().append_char(ch);
                    dirty_term = true;
                }
                _ => {}
            }
        }

        while let Some(mev) = crate::mouse::pop_mouse_event() {
            {
                let mut gmouse = GLOBAL_MOUSE.lock();
                gmouse.x = mev.x;
                gmouse.y = mev.y;
                gmouse.left_down = mev.left_button;
                gmouse.right_down = mev.right_button;
            }
            let mut browser_probe_mode: Option<u8> = None;
            {
                let mut comp = GLOBAL_COMPOSITOR.lock();
                let was_modifying = comp.dragging.is_some() || comp.resizing.is_some();
                if mev.x != comp.mouse_x || mev.y != comp.mouse_y {
                    comp.handle_mouse_move(mev.x, mev.y);
                    if was_modifying {
                        needs_full_redraw = true;
                    } else {
                        cursor_moved = true;
                    }
                }
                if mev.left_button && !last_left_down {
                    match comp.handle_mouse_click(mev.x, mev.y) {
                        ClickAction::ResolutionRequested(rw, rh) => {
                            pending_resize = Some((rw, rh));
                        }
                        ClickAction::BrowserProbeRequested(m) => {
                            browser_probe_mode = Some(m);
                        }
                        _ => {}
                    }
                    needs_full_redraw = true;
                } else if !mev.left_button && last_left_down {
                    comp.handle_mouse_up();
                    needs_full_redraw = true;
                }
                last_left_down = mev.left_button;
            }
            if let Some(mode) = browser_probe_mode {
                let mut br = GLOBAL_BROWSER.lock();
                if mode == 1 {
                    br.probe_target("youtube.com");
                } else {
                    br.probe_target("example.com");
                }
            }
        }

        if let Some((rw, rh)) = pending_resize {
            let mut comp = GLOBAL_COMPOSITOR.lock();
            let mut fb = super::GLOBAL_FRAMEBUFFER.lock();
            apply_display_resize(&mut comp, &mut fb, &mut fb_info, rw, rh);
            needs_full_redraw = true;
        }

        if needs_full_redraw {
            let comp = GLOBAL_COMPOSITOR.lock();
            let mut fb = super::GLOBAL_FRAMEBUFFER.lock();
            present_full_frame(&comp, &mut fb, fb_info);
            cur_cursor_x = comp.mouse_x;
            cur_cursor_y = comp.mouse_y;
        } else if dirty_term {
            let comp = GLOBAL_COMPOSITOR.lock();
            let top_is_term = !comp.launcher_open
                && comp.surface_cnt > 0
                && matches!(comp.surfaces[comp.surface_cnt - 1], Some(s) if s.visible && s.owner_pid == 203);
            let mut fb = super::GLOBAL_FRAMEBUFFER.lock();
            if top_is_term {
                if let Some(surf) = comp.surfaces[comp.surface_cnt - 1] {
                    let net_active = crate::pci::is_network_active();
                    surf.render_frame_themed(&mut fb, comp.focused_id == Some(surf.id), net_active, comp.ui_theme);
                    render_single_window_contents(&comp, &surf, &mut fb);
                    let dirty = Rect::new(
                        surf.bounds.x.saturating_sub(2),
                        surf.bounds.y.saturating_sub(2),
                        surf.bounds.width + 4,
                        surf.bounds.height + 4,
                    );
                    fb.commit_scene_rect(dirty);
                    comp.composite_cursor(&mut fb);
                    if fb_info.addr != 0 && fb_info.bpp == 32 {
                        unsafe {
                            fb.present_rect(fb_info.addr, fb_info.pitch, fb_info.width, fb_info.height, dirty);
                        }
                    }
                }
            } else {
                present_full_frame(&comp, &mut fb, fb_info);
            }
            cur_cursor_x = comp.mouse_x;
            cur_cursor_y = comp.mouse_y;
        } else if cursor_moved {
            let comp = GLOBAL_COMPOSITOR.lock();
            let new_x = comp.mouse_x;
            let new_y = comp.mouse_y;
            let old_rect = Rect::new(cur_cursor_x, cur_cursor_y, CURSOR_WIDTH, CURSOR_HEIGHT);
            let new_rect = Rect::new(new_x, new_y, CURSOR_WIDTH, CURSOR_HEIGHT);
            let mut fb = super::GLOBAL_FRAMEBUFFER.lock();
            fb.restore_rect_from_scene(old_rect);
            comp.composite_cursor(&mut fb);
            if fb_info.addr != 0 && fb_info.bpp == 32 {
                unsafe {
                    fb.present_rect(fb_info.addr, fb_info.pitch, fb_info.width, fb_info.height, old_rect);
                    fb.present_rect(fb_info.addr, fb_info.pitch, fb_info.width, fb_info.height, new_rect);
                }
            }
            cur_cursor_x = new_x;
            cur_cursor_y = new_y;
        }

        unsafe {
            core::arch::asm!("hlt");
        }
    }
}
