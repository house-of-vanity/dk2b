fn main() {
    use naga::{back::spv, front::wgsl, valid};
    println!("cargo:rerun-if-changed=src/hud.wgsl");
    let source = include_str!("src/hud.wgsl");
    let module = wgsl::parse_str(source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
    let info = valid::Validator::new(
        valid::ValidationFlags::all(),
        valid::Capabilities::PUSH_CONSTANT,
    )
    .validate(&module)
    .expect("Invalid HUD shader");
    // Positions already use Vulkan's top-left framebuffer origin.
    let mut options = spv::Options::default();
    options
        .flags
        .remove(spv::WriterFlags::ADJUST_COORDINATE_SPACE);
    let words = spv::write_vec(&module, &info, &options, None).expect("HUD SPIR-V");
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    std::fs::write(
        out.join("hud.spv"),
        words
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect::<Vec<_>>(),
    )
    .unwrap();

    // The loader and every layer export the same entry point names. On ELF our
    // negotiation table must reference this library's functions even when the
    // host has loaded libvulkan globally.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo:rustc-link-arg-cdylib=-Wl,-Bsymbolic-functions");
    }
}
