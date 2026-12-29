//! HiGHS comes from highs-sys: the library pkg-config finds, else built from source (optimized
//! through the root `.cargo/config.toml`). This script only passes on the location of scip-sys's
//! prebuilt SCIP.

use std::{env, path::Path};

fn main() {
    let t = env::var("TARGET").unwrap();
    println!("cargo:rerun-if-changed=build.rs");
    // Dependents (examples) read this as DEP_FACTORY_LP_SCIP_LIBDIR, to give their binaries an rpath.
    if let Ok(lib) = env::var("DEP_SCIP_LIBDIR") {
        println!("cargo:scip_libdir={lib}");
        // GCG, the Dantzig–Wolfe solver of the same bundle (dw.rs).
        println!("cargo:rustc-link-lib=dylib={}", if t.contains("windows") { "libgcg" } else { "gcg" });
    }
    if t.contains("windows") {
        copy_scip_dlls();
    }
}

/// Windows has no rpath: put the DLLs of scip-sys's prebuilt SCIP beside the binaries in the
/// profile directory (target/<profile>), where the loader looks first. `cargo test` and `cargo
/// run` also find them through the link-search path, but a binary started directly needs this.
fn copy_scip_dlls() {
    let lib = env::var("DEP_SCIP_LIBDIR").expect("scip-sys did not report its library directory");
    let bin = Path::new(&lib).join("../bin");
    let out = env::var("OUT_DIR").unwrap();
    let prof = Path::new(&out).ancestors().nth(3).unwrap();
    for e in std::fs::read_dir(&bin).unwrap_or_else(|e| panic!("{}: {e}", bin.display())) {
        let p = e.unwrap().path();
        if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("dll")) {
            let to = prof.join(p.file_name().unwrap());
            if !to.exists() {
                std::fs::copy(&p, &to).unwrap();
            }
        }
    }
}
