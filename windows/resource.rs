fn main() -> Result<(), Box<dyn std::error::Error>> {
    const ICON: &str = "../../presentation/assets/lotus.ico";
    println!("cargo:rerun-if-changed={ICON}");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon(ICON)
            .compile()?;
    }
    if std::env::var("CARGO_PKG_NAME").as_deref() == Ok("lotus-app") {
        let file = std::env::current_dir()?.join("shell.manifest");
        println!("cargo:rerun-if-changed=shell.manifest");
        println!("cargo:rustc-link-arg-bin=lotus-shell=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bin=lotus-shell=/MANIFESTINPUT:{}",
            file.display()
        );
    }
    Ok(())
}
