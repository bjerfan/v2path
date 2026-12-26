fn main() {
    if std::env::var_os("CARGO_FEATURE_SLINT").is_some() {
        slint_build::compile("src/window.slint").expect("Slint frontend");
        let mut resource = winresource::WindowsResource::new();
        resource
            .set_icon("../assets/secondnet.ico")
            .set("ProductName", "V2Path")
            .set(
                "FileDescription",
                concat!("V2Path ", env!("CARGO_PKG_VERSION")),
            )
            .set(
                "FileVersion",
                concat!(
                    env!("CARGO_PKG_VERSION_MAJOR"),
                    ".",
                    env!("CARGO_PKG_VERSION_MINOR"),
                    ".",
                    env!("CARGO_PKG_VERSION_PATCH"),
                    ".0"
                ),
            )
            .set("ProductVersion", env!("CARGO_PKG_VERSION"))
            .set("CompanyName", "ZzeK");
        // Cargo runs debug test harnesses without a Windows elevation prompt.
        if std::env::var("PROFILE").as_deref() == Ok("release") {
            resource.set_manifest(include_str!("app.manifest"));
        }
        resource
            .compile_for("V2Path")
            .expect("Windows icon resource");
    }
}
