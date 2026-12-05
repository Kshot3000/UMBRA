//! Build step for the `cuda` feature: compile kernels/fused_ntt.cu with
//! nvcc into a static library. Without the feature this script does
//! nothing and the crate is the pure-Rust fallback (CPU-only machines and
//! CI keep building and testing green).
//!
//! With the feature on, a missing nvcc is a hard build error with an
//! actionable message — never a silent stub that claims CUDA.

use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=kernels/fused_ntt.cu");
    if env::var_os("CARGO_FEATURE_CUDA").is_none() {
        return;
    }

    let cuda_home = env::var_os("CUDA_PATH")
        .map(PathBuf::from)
        .or_else(|| {
            let default = PathBuf::from("/usr/local/cuda");
            if default.exists() {
                Some(default)
            } else {
                None
            }
        })
        .expect("feature `cuda`: CUDA toolkit not found. Set CUDA_PATH or install the toolkit (expected /usr/local/cuda).");
    let nvcc = cuda_home.join("bin").join("nvcc");
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let is_msvc = env::var("CARGO_CFG_TARGET_ENV").map(|v| v == "msvc").unwrap_or(false);
    let obj = out_dir.join(if is_msvc { "fused_ntt.obj" } else { "fused_ntt.o" });
    let lib = out_dir.join(if is_msvc { "umbra_fused_ntt.lib" } else { "libumbra_fused_ntt.a" });

    let status = Command::new(&nvcc)
        .args([
            "-O3",
            "-std=c++17",
            // RTX 3090 (sm_86) is the project's measured target; PTX for
            // compute_86 keeps the object loadable on later architectures.
            "-gencode",
            "arch=compute_86,code=sm_86",
            "-gencode",
            "arch=compute_86,code=compute_86",
            "-c",
        ])
        .arg("kernels/fused_ntt.cu")
        .arg("-o")
        .arg(&obj)
        .status()
        .expect("feature `cuda`: failed to spawn nvcc");
    assert!(status.success(), "feature `cuda`: nvcc failed on kernels/fused_ntt.cu");

    // Package the object into a static library. MSVC hosts have lib.exe
    // (from the VC toolchain) and no `ar`; GNU/Clang hosts have `ar`.
    if is_msvc {
        // vcvarsall sets LIB to the VC lib directory, which contains
        // lib.exe; fall back to PATH if it is not set.
        let vc_lib = env::var("LIB")
            .unwrap_or_default()
            .split(';')
            .filter_map(|d| {
                let p = PathBuf::from(d.trim()).join("lib.exe");
                p.exists().then_some(p)
            })
            .next();
        let lib_exe = vc_lib.unwrap_or_else(|| PathBuf::from("lib.exe"));
        // MSVC lib.exe takes the output as /OUT:filename (single argument);
        // a space-separated /OUT treats the path as an input file.
        let out = format!("/OUT:{}", lib.display());
        let status = Command::new(&lib_exe)
            .arg(&out)
            .arg(&obj)
            .status()
            .expect("failed to spawn lib.exe (MSVC toolchain not on PATH?)");
        assert!(status.success(), "lib.exe failed while packaging umbra_fused_ntt.lib");
    } else {
        let status = Command::new("ar")
            .arg("crs")
            .arg(&lib)
            .arg(&obj)
            .status()
            .expect("failed to spawn ar");
        assert!(status.success(), "ar failed while packaging libumbra_fused_ntt.a");
    }

    println!("cargo:rustc-link-search=native={}", out_dir.display());
    println!("cargo:rustc-link-lib=static=umbra_fused_ntt");
    // CUDA library layout differs by host: lib64 on Linux, lib/x64 (or
    // lib) on Windows.
    let cuda_lib = if is_msvc {
        let p = cuda_home.join("lib").join("x64");
        if p.exists() {
            p
        } else {
            cuda_home.join("lib")
        }
    } else {
        let p = cuda_home.join("lib64");
        if p.exists() {
            p
        } else {
            cuda_home.join("lib")
        }
    };
    println!("cargo:rustc-link-search=native={}", cuda_lib.display());
    println!("cargo:rustc-link-lib=dylib=cudart");
    if is_msvc {
        println!("cargo:rustc-link-lib=dylib=msvcprt");
    } else {
        println!("cargo:rustc-link-lib=dylib=stdc++");
    }
}
