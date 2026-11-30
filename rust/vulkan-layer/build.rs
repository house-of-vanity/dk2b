fn main() {
    // The loader and every layer export the same entry point names. On ELF our
    // negotiation table must reference this library's functions even when the
    // host has loaded libvulkan globally.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo:rustc-link-arg-cdylib=-Wl,-Bsymbolic-functions");
    }
}
