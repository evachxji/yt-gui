fn main() {
    println!("cargo:rerun-if-changed=assets/icon-c1.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("assets/icon-c1.ico")
            .compile()
            .expect("failed to embed C1 Windows icon");
    }
}
