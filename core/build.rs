// NOVA_OS - core/build.rs
//
// يجمع boot/entry.asm عبر nasm إلى كائن ELF32، ثم يوجه rustc لربطه مع
// نواة Rust باستخدام boot/linker.ld كخريطة ذاكرة موحدة.

use std::path::PathBuf;
use std::process::Command;

fn main() {
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let asm_src = PathBuf::from("../boot/entry.asm");
    let obj_path = out_dir.join("entry.o");
    let linker_script = PathBuf::from("../boot/linker.ld");

    println!("cargo:rerun-if-changed={}", asm_src.display());
    println!("cargo:rerun-if-changed={}", linker_script.display());

    let status = Command::new("nasm")
        .args([
            "-f", "elf64",
            asm_src.to_str().unwrap(),
            "-o", obj_path.to_str().unwrap(),
        ])
        .status()
        .expect("فشل تشغيل nasm - تأكد أنه مثبت (apt install nasm)");

    if !status.success() {
        panic!("nasm فشل في تجميع entry.asm");
    }

    println!("cargo:rustc-link-arg={}", obj_path.display());
    println!("cargo:rustc-link-arg=-T{}", linker_script.display());
    println!("cargo:rustc-link-arg=-no-pie");
}
