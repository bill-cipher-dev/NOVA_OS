// NOVA_OS - services/vfs/src/mount.rs
// Mount Point Table & Path Resolution

#![no_std]
#![allow(dead_code)]

pub const MAX_MOUNTS: usize = 8;
pub const MAX_PATH_LEN: usize = 64;

#[derive(Copy, Clone, Debug)]
pub struct MountPoint {
    pub path: &'static str,
    pub fs_type: &'static str,
    pub device_id: u64,
    pub active: bool,
}

pub struct MountTable {
    pub mounts: [MountPoint; MAX_MOUNTS],
    pub count: usize,
}

impl MountTable {
    pub const fn new() -> Self {
        Self {
            mounts: [MountPoint {
                path: "",
                fs_type: "",
                device_id: 0,
                active: false,
            }; MAX_MOUNTS],
            count: 0,
        }
    }

    pub fn mount(&mut self, path: &'static str, fs_type: &'static str, device_id: u64) -> bool {
        if self.count >= MAX_MOUNTS {
            return false;
        }
        self.mounts[self.count] = MountPoint {
            path,
            fs_type,
            device_id,
            active: true,
        };
        self.count += 1;
        true
    }

    pub fn resolve(&self, path: &str) -> Option<&MountPoint> {
        for i in 0..self.count {
            if self.mounts[i].active && path.starts_with(self.mounts[i].path) {
                return Some(&self.mounts[i]);
            }
        }
        None
    }
}
