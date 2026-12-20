use std::path::PathBuf;
use std::process::Command;

fn compile_c_obj(src_rel: &str, obj_name: &str, out_dir: &PathBuf) -> PathBuf {
    let src = PathBuf::from(src_rel);
    let obj = out_dir.join(obj_name);
    println!("cargo:rerun-if-changed={}", src.display());

    let status = Command::new("gcc")
        .args([
            "-m64",
            "-ffreestanding",
            "-fstack-protector-strong",
            "-mstack-protector-guard=global",
            "-mno-red-zone",
            "-fno-pic",
            "-fno-pie",
            "-mcmodel=small",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-O2",
            "-I../include",
            "-I../bsot",
            "-c",
            src.to_str().unwrap(),
            "-o",
            obj.to_str().unwrap(),
        ])
        .status()
        .expect("gcc execution failed");

    if !status.success() {
        panic!("gcc failed compiling {}", src.display());
    }
    obj
}

fn main() {
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let asm_src = PathBuf::from("../boot/x86_64/entry.asm");
    let entry_obj = out_dir.join("entry.o");
    let rec_asm = PathBuf::from("../recovery_vault/recovery_boot.asm");
    let rec_obj = out_dir.join("recovery_boot.o");
    let linker_script = PathBuf::from("../boot/linker.ld");

    println!("cargo:rerun-if-changed={}", asm_src.display());
    println!("cargo:rerun-if-changed={}", rec_asm.display());
    println!("cargo:rerun-if-changed={}", linker_script.display());
    println!("cargo:rerun-if-changed=../bsot/integrity/bsot_integrity.h");

    for (src, obj) in [(&asm_src, &entry_obj), (&rec_asm, &rec_obj)] {
        let status = Command::new("nasm")
            .args([
                "-f",
                "elf64",
                "-Werror",
                src.to_str().unwrap(),
                "-o",
                obj.to_str().unwrap(),
            ])
            .status()
            .expect("nasm execution failed");

        if !status.success() {
            panic!("nasm failed assembling {}", src.display());
        }
    }

    let objects = [
        entry_obj,
        rec_obj,
        compile_c_obj("../boot/x86_64/paging_init.c", "paging_init.o", &out_dir),
        compile_c_obj("../boot/x86_64/stage2.c", "stage2.o", &out_dir),
        compile_c_obj("../bsot/integrity/hash_verify.c", "bsot_hash_verify.o", &out_dir),
        compile_c_obj("../bsot/integrity/signature_check.c", "bsot_signature_check.o", &out_dir),
        compile_c_obj("../bsot/integrity/tamper_detector.c", "bsot_tamper_detector.o", &out_dir),
        compile_c_obj("../bsot/bsot_main.c", "bsot_main.o", &out_dir),
    ];

    for obj in &objects {
        println!("cargo:rustc-link-arg={}", obj.display());
    }
    println!("cargo:rustc-link-arg=-T{}", linker_script.display());
    println!("cargo:rustc-link-arg=-no-pie");
}
