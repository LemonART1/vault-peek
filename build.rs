fn main() {
    #[cfg(windows)]
    {
        let mut resource = winresource::WindowsResource::new();
        if std::path::Path::new("assets/icon.ico").exists() {
            resource.set_icon("assets/icon.ico");
        }
        resource.set("ProductName", "Vault Peek");
        resource.set("FileDescription", "Vault Peek instant file viewer");
        resource.set("LegalCopyright", "Copyright (c) 2026 LemonART1");
        let _ = resource.compile();
    }
}
