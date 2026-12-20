fn main() {
    #[cfg(target_os = "windows")]
    {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..");
        let manifest = root.join("app.manifest");
        let res = root.join("assets").join("rustcraft.res");
        println!("cargo:rerun-if-changed={}", manifest.display());
        println!("cargo:rerun-if-changed={}", res.display());
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", manifest.display());
        if res.exists() {
            println!("cargo:rustc-link-arg={}", res.display());
        }
    }
}
