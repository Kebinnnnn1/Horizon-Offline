fn main() {
    println!("cargo:rerun-if-env-changed=HORIZON_ENGINE_URL");
    #[cfg(target_os = "windows")]
    {
        println!("cargo:rerun-if-changed=assets/horizon.ico");
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/horizon.ico");
        res.set("ProductName", "Horizon Offline");
        res.set("FileDescription", "Horizon Offline Launcher");
        if let Err(err) = res.compile() {
            println!("cargo:warning=Could not embed Windows icon: {err}");
        }
    }
}
