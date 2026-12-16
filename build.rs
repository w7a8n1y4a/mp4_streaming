use std::{env, path::PathBuf};

fn main() {
    const BUNDLE_DIR: &str = "MP4_STREAMING_BUNDLE_DIR";
    println!("cargo:rerun-if-env-changed={BUNDLE_DIR}");
    if env::var_os("CARGO_FEATURE_PORTABLE").is_none() {
        return;
    }

    let directory = PathBuf::from(env::var_os(BUNDLE_DIR).expect(
        "Set MP4_STREAMING_BUNDLE_DIR to the directory containing media.tar.xz and ca-certificates.crt",
    ));
    let directory = directory
        .canonicalize()
        .expect("MP4_STREAMING_BUNDLE_DIR must exist");
    for file in ["media.tar.xz", "ca-certificates.crt"] {
        let path = directory.join(file);
        println!("cargo:rerun-if-changed={}", path.display());
        assert!(path.is_file(), "Missing bundle file {}", path.display());
    }
    println!("cargo:rustc-env={BUNDLE_DIR}={}", directory.display());
}
