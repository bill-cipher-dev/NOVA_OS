#![allow(dead_code)]

// NOVA_OS - services/vfs/src/ramfs.rs
//
// نظام الملفات في الذاكرة (In-Memory RAM File System)

use super::inode::{Inode, InodeId, MAX_FILE_SIZE};

pub const MAX_INODES: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VfsError {
    NotFound,
    AlreadyExists,
    PermissionDenied,
    TableFull,
    FileTooLarge,
}

pub struct RamFs {
    inodes: [Option<Inode>; MAX_INODES],
    count:  usize,
    next_id: u64,
}

impl RamFs {
    pub const fn new() -> Self {
        Self {
            inodes: [const { None }; MAX_INODES],
            count: 0,
            next_id: 1,
        }
    }

    /// تهيئة نظام الملفات الافتراضي مع الملفات الأساسية للنظام
    pub fn init_defaults(&mut self) {
        let id1 = self.alloc_id();
        let _ = self.insert(Inode::new_device(InodeId(id1), "/dev/console"));

        let id2 = self.alloc_id();
        let _ = self.insert(Inode::new_file(
            InodeId(id2),
            "/etc/motd",
            b"Welcome to NOVA_OS Microkernel!",
        ));

        let id3 = self.alloc_id();
        let _ = self.insert(Inode::new_file(
            InodeId(id3),
            "/etc/passwd",
            b"root:x:0:0:supervisor:/root:/bin/nova_shell\nuser:x:1000:1000:user:/home/user:/bin/nova_shell",
        ));
    }

    fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn insert(&mut self, inode: Inode) -> Result<InodeId, VfsError> {
        if self.count >= MAX_INODES {
            return Err(VfsError::TableFull);
        }
        let id = inode.id;
        for slot in self.inodes.iter_mut() {
            if slot.is_none() {
                *slot = Some(inode);
                self.count += 1;
                return Ok(id);
            }
        }
        Err(VfsError::TableFull)
    }

    pub fn lookup(&self, name: &str) -> Option<&Inode> {
        for slot in self.inodes.iter() {
            if let Some(inode) = slot {
                if inode.name_as_str() == name {
                    return Some(inode);
                }
            }
        }
        None
    }

    pub fn lookup_mut(&mut self, name: &str) -> Option<&mut Inode> {
        for slot in self.inodes.iter_mut() {
            if let Some(inode) = slot {
                if inode.name_as_str() == name {
                    return Some(inode);
                }
            }
        }
        None
    }

    pub fn read(&self, path: &str) -> Result<&[u8], VfsError> {
        let inode = self.lookup(path).ok_or(VfsError::NotFound)?;
        if !inode.meta.permissions.can_read() {
            return Err(VfsError::PermissionDenied);
        }
        Ok(&inode.data[..inode.meta.size])
    }

    pub fn write(&mut self, path: &str, data: &[u8]) -> Result<usize, VfsError> {
        let inode = self.lookup_mut(path).ok_or(VfsError::NotFound)?;
        if !inode.meta.permissions.can_write() {
            return Err(VfsError::PermissionDenied);
        }
        let copy_len = if data.len() > MAX_FILE_SIZE { MAX_FILE_SIZE } else { data.len() };
        inode.data[..copy_len].copy_from_slice(&data[..copy_len]);
        inode.meta.size = copy_len;
        Ok(copy_len)
    }

    pub fn count(&self) -> usize {
        self.count
    }

    pub fn for_each<F: FnMut(&Inode)>(&self, mut f: F) {
        for slot in self.inodes.iter() {
            if let Some(inode) = slot {
                f(inode);
            }
        }
    }
}
