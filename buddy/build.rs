fn main() {
    println!("cargo:rerun-if-changed=../packaging/assets/dk2b.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let version = std::env::var("CARGO_PKG_VERSION").expect("Cargo package version");
    let numeric = [
        env!("CARGO_PKG_VERSION_MAJOR"),
        env!("CARGO_PKG_VERSION_MINOR"),
        env!("CARGO_PKG_VERSION_PATCH"),
        "0",
    ]
    .into_iter()
    .try_fold(0_u64, |value, part| {
        part.parse::<u16>()
            .map(|component| (value << 16) | u64::from(component))
    })
    .expect("Windows version components must fit in 16 bits");

    let mut resources = winresource::WindowsResource::new();
    resources
        .set_icon("../packaging/assets/dk2b.ico")
        .set("ProductName", "Buddy")
        .set("FileDescription", "Buddy — Dota 2 and Ravenswatch companion")
        .set("CompanyName", "Hexor")
        .set("InternalName", "buddy")
        .set("OriginalFilename", "buddy.exe")
        .set("FileVersion", &version)
        .set("ProductVersion", &version)
        .set_version_info(winresource::VersionInfo::FILEVERSION, numeric)
        .set_version_info(winresource::VersionInfo::PRODUCTVERSION, numeric);
    if !env!("CARGO_PKG_VERSION_PRE").is_empty() {
        resources.set_version_info(winresource::VersionInfo::FILEFLAGS, 0x2);
    }
    resources
        .compile()
        .expect("Compile Windows icon and version resources");
}
