#![allow(dead_code)]

// NOVA_OS - services/vfs/src/inode.rs
//
// تمثيل العقد الفهرسية (Inodes) وتصاريح الملفات في VFS Daemon

/// معرّف العقدة الفهرسية
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InodeId(pub u64);

/// نوع مدخل نظام الملفات
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileType {
    RegularFile,
    Directory,
    Device,
    Symlink,
}

/// أذونات POSIX-lite
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Permissions(pub u16);

impl Permissions {
    pub const READ:    Permissions = Permissions(0o444);
    pub const WRITE:   Permissions = Permissions(0o222);
    pub const EXEC:    Permissions = Permissions(0o111);
    pub const DEFAULT: Permissions = Permissions(0o644);
    pub const DIR_DEF: Permissions = Permissions(0o755);

    pub fn can_read(&self) -> bool { self.0 & 0o400 != 0 }
    pub fn can_write(&self) -> bool { self.0 & 0o200 != 0 }
    pub fn can_exec(&self) -> bool { self.0 & 0o100 != 0 }
}

/// بيانات وصفية للعقدة الفهرسية
#[derive(Debug, Clone, Copy)]
pub struct InodeMetadata {
    pub file_type:   FileType,
    pub permissions: Permissions,
    pub size:        usize,
    pub inode_id:    InodeId,
}

/// سعة الملف الواحد في الذاكرة (1KB)
pub const MAX_FILE_SIZE: usize = 1024;
pub const MAX_NAME_LEN: usize = 32;

/// تمثيل ملف أو مجلد في نظام الملفات
#[derive(Clone, Copy)]
pub struct Inode {
    pub id:       InodeId,
    pub name:     [u8; MAX_NAME_LEN],
    pub name_len: usize,
    pub meta:     InodeMetadata,
    pub data:     [u8; MAX_FILE_SIZE],
}

impl Inode {
    pub const fn empty() -> Self {
        Self {
            id: InodeId(0),
            name: [0u8; MAX_NAME_LEN],
            name_len: 0,
            meta: InodeMetadata {
                file_type: FileType::RegularFile,
                permissions: Permissions::DEFAULT,
                size: 0,
                inode_id: InodeId(0),
            },
            data: [0u8; MAX_FILE_SIZE],
        }
    }

    pub fn new_file(id: InodeId, name: &str, initial_content: &[u8]) -> Self {
        let mut inode = Self::empty();
        inode.id = id;
        inode.meta.inode_id = id;
        inode.meta.file_type = FileType::RegularFile;
        inode.meta.permissions = Permissions::DEFAULT;

        let nbytes = name.as_bytes();
        let copy_len = if nbytes.len() > MAX_NAME_LEN { MAX_NAME_LEN } else { nbytes.len() };
        let mut i = 0;
        while i < copy_len {
            inode.name[i] = nbytes[i];
            i += 1;
        }
        inode.name_len = copy_len;

        let content_len = if initial_content.len() > MAX_FILE_SIZE { MAX_FILE_SIZE } else { initial_content.len() };
        let mut j = 0;
        while j < content_len {
            inode.data[j] = initial_content[j];
            j += 1;
        }
        inode.meta.size = content_len;
        inode
    }

    pub fn new_device(id: InodeId, name: &str) -> Self {
        let mut inode = Self::new_file(id, name, b"");
        inode.meta.file_type = FileType::Device;
        inode.meta.permissions = Permissions(0o660);
        inode
    }

    pub fn name_as_str(&self) -> &str {
        match core::str::from_utf8(&self.name[..self.name_len]) {
            Ok(s) => s,
            Err(_) => "unknown",
        }
    }
}
