fn main() {
    // WebAssembly gives a module 1 MB of stack unless told otherwise. The
    // parser limits how deeply a program may nest; this is room for that.
    if std::env::var("CARGO_CFG_TARGET_FAMILY").is_ok_and(|family| family == "wasm") {
        println!("cargo:rustc-cdylib-link-arg=-zstack-size=8388608");
    }
}
