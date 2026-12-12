use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=WORDCEL_TURKISH_GRAPH");
    let dest = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("turkish.json.gz");
    if let Some(file) = env::var_os("WORDCEL_TURKISH_GRAPH") {
        let file = fs::canonicalize(file).expect("prepared Turkish graph");
        println!("cargo:rerun-if-changed={}", file.display());
        fs::copy(file, dest).unwrap();
    } else {
        fs::write(dest, []).unwrap();
    }
}
