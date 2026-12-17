fn main() -> std::io::Result<()> {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    #[cfg(windows)]
    {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("assets/icon.ico");
        resource.set("ProductName", "Vault Peek");
        resource.set("FileDescription", "Vault Peek instant file viewer");
        resource.set("LegalCopyright", "Copyright (c) 2026 LemonART1");
        resource.compile()?;
    }
    Ok(())
}
