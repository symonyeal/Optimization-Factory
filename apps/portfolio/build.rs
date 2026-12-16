//! Fingerprint the code and workspace configuration used by portfolio certificates.
#[path = "src/digest.rs"]
mod digest;

fn main() {
    println!("cargo:rustc-env=PF_SOURCE={}", digest::source(std::path::Path::new(".")));
    for p in digest::SOURCES.iter().chain(digest::CODE) {
        println!("cargo:rerun-if-changed={p}");
    }
}
