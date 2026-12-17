fn main() {
    if std::env::var_os("CARGO_FEATURE_SLINT").is_some() {
        slint_build::compile("src/window.slint").expect("Slint frontend");
        let mut resource = winresource::WindowsResource::new();
        resource
            .set_icon("../assets/secondnet.ico")
            .set("ProductName", "V2Path")
            .set("FileDescription", "V2Path 4.0.0")
            .set("FileVersion", "4.0.0.0")
            .set("ProductVersion", "4.0.0")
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
