// NOVA_OS - core/src/elf.rs
// Phase 28: ELF64 Executable Loader & Segment Verification
//
// يوفر هذا الملف محلل ومعالج ملفات ELF64 التنفيذية لمساحة المستخدم،
// ويتحقق من سلامة المقاطع وتطبيق سياسات الأمان الصارمة W^X.

#![allow(dead_code)]

pub const ELF_MAGIC: [u8; 4] = [0x7F, b'E', b'L', b'F'];
pub const ELF_CLASS_64: u8 = 2;
pub const ELF_DATA_LSB: u8 = 1;
pub const ELF_MACHINE_X86_64: u16 = 0x3E;

pub const PT_NULL: u32 = 0;
pub const PT_LOAD: u32 = 1;
pub const PT_DYNAMIC: u32 = 2;
pub const PT_INTERP: u32 = 3;
pub const PT_NOTE: u32 = 4;
pub const PT_SHLIB: u32 = 5;
pub const PT_PHDR: u32 = 6;
pub const PT_TLS: u32 = 7;

pub const PF_X: u32 = 1; // Executable
pub const PF_W: u32 = 2; // Writable
pub const PF_R: u32 = 4; // Readable

#[repr(C, packed)]
#[derive(Copy, Clone, Debug)]
pub struct Elf64Header {
    pub ident: [u8; 16],
    pub elf_type: u16,
    pub machine: u16,
    pub version: u32,
    pub entry: u64,
    pub phoff: u64,
    pub shoff: u64,
    pub flags: u32,
    pub ehsize: u16,
    pub phentsize: u16,
    pub phnum: u16,
    pub shentsize: u16,
    pub shnum: u16,
    pub shstrndx: u16,
}

#[repr(C, packed)]
#[derive(Copy, Clone, Debug)]
pub struct Elf64Phdr {
    pub p_type: u32,
    pub p_flags: u32,
    pub p_offset: u64,
    pub p_vaddr: u64,
    pub p_paddr: u64,
    pub p_filesz: u64,
    pub p_memsz: u64,
    pub p_align: u64,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ElfError {
    BufferTooSmall,
    InvalidMagic,
    UnsupportedClass,
    UnsupportedEndian,
    UnsupportedMachine,
    InvalidPhdrOffset,
    WXViolation, // شريحة تطلب كتابة وتنفيذ في نفس الوقت
}

#[derive(Copy, Clone, Debug)]
pub struct LoadedSegment {
    pub vaddr: u64,
    pub memsz: u64,
    pub filesz: u64,
    pub offset: u64,
    pub flags: u32,
    pub is_executable: bool,
    pub is_writable: bool,
}

pub struct ElfParsedImage {
    pub entry_point: u64,
    pub segments: [LoadedSegment; 8],
    pub segment_count: usize,
}

impl ElfParsedImage {
    pub const fn empty() -> Self {
        Self {
            entry_point: 0,
            segments: [LoadedSegment {
                vaddr: 0,
                memsz: 0,
                filesz: 0,
                offset: 0,
                flags: 0,
                is_executable: false,
                is_writable: false,
            }; 8],
            segment_count: 0,
        }
    }
}

pub fn parse_elf64(data: &[u8]) -> Result<ElfParsedImage, ElfError> {
    if data.len() < core::mem::size_of::<Elf64Header>() {
        return Err(ElfError::BufferTooSmall);
    }

    let hdr = unsafe { &*(data.as_ptr() as *const Elf64Header) };

    // 1. التحقق من التوقيع الرقمي للترويسة
    if hdr.ident[0..4] != ELF_MAGIC {
        return Err(ElfError::InvalidMagic);
    }
    if hdr.ident[4] != ELF_CLASS_64 {
        return Err(ElfError::UnsupportedClass);
    }
    if hdr.ident[5] != ELF_DATA_LSB {
        return Err(ElfError::UnsupportedEndian);
    }
    if hdr.machine != ELF_MACHINE_X86_64 {
        return Err(ElfError::UnsupportedMachine);
    }

    let mut image = ElfParsedImage::empty();
    image.entry_point = hdr.entry;

    let phoff = hdr.phoff as usize;
    let phnum = hdr.phnum as usize;
    let phentsize = hdr.phentsize as usize;

    if phoff + phnum * phentsize > data.len() {
        return Err(ElfError::InvalidPhdrOffset);
    }

    for i in 0..phnum {
        let ph_ptr = unsafe {
            data.as_ptr().add(phoff + i * phentsize) as *const Elf64Phdr
        };
        let ph = unsafe { &*ph_ptr };

        if ph.p_type == PT_LOAD {
            let is_exec = (ph.p_flags & PF_X) != 0;
            let is_write = (ph.p_flags & PF_W) != 0;

            // تطبيق قاعدة W^X الصارمة: منع أي شريحة تكون قابلة للكتابة والتنفيذ معاً
            if is_exec && is_write {
                return Err(ElfError::WXViolation);
            }

            if image.segment_count < 8 {
                image.segments[image.segment_count] = LoadedSegment {
                    vaddr: ph.p_vaddr,
                    memsz: ph.p_memsz,
                    filesz: ph.p_filesz,
                    offset: ph.p_offset,
                    flags: ph.p_flags,
                    is_executable: is_exec,
                    is_writable: is_write,
                };
                image.segment_count += 1;
            }
        }
    }

    Ok(image)
}
