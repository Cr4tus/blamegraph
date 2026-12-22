fn main() {
    // Export symbols from the executable so the allocation shim can name frames.
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "linux") {
        println!("cargo:rustc-link-arg-bins=-rdynamic");
    }
}
