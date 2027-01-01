fn main() {
    println!("cargo:rerun-if-changed=cuda/msm.cu");
    println!("cargo:rerun-if-env-changed=NVCC");
    println!("cargo:rerun-if-env-changed=UMBRA_CUDA_ARCH");
    #[cfg(feature = "cuda")]
    {
        let sppark = std::env::var("DEP_SPPARK_ROOT").expect("sppark exports its root");
        // Code for the RTX 30 series runs on the 40 and 50 series too, through
        // the intermediate form that their driver compiles on first use.
        let arch = std::env::var("UMBRA_CUDA_ARCH").unwrap_or_else(|_| "80".into());
        let mut nv = cc::Build::new();
        nv.cuda(true)
            .opt_level(3)
            .flag("-std=c++17")
            .flag(format!(
                "-gencode=arch=compute_{arch},code=[sm_{arch},compute_{arch}]"
            ))
            .define("FEATURE_BLS12_381", None)
            .define("TAKE_RESPONSIBILITY_FOR_ERROR_MESSAGE", None)
            .include(sppark)
            .file("cuda/msm.cu");
        if let Ok(blst) = std::env::var("DEP_BLST_C_SRC") {
            nv.include(blst);
        }
        // blst picks its assembly by the building machine, and the names of its
        // routines go with the choice. Ask for the same ones.
        #[cfg(target_arch = "x86_64")]
        if std::is_x86_feature_detected!("adx") {
            nv.define("__ADX__", None);
        }
        nv.compile("umbra_veil_msm");
    }
}
