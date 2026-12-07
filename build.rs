fn main() {
    println!("cargo:rerun-if-env-changed=HORIZON_ENGINE_URL");
    #[cfg(target_os = "windows")]
    {
        println!("cargo:rerun-if-changed=assets/horizon.ico");
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/horizon.ico");
        res.set("ProductName", "Horizon Offline");
        res.set("FileDescription", "Horizon Offline Launcher");
        res.set_manifest(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
    </application>
  </compatibility>
</assembly>"#,
        );
        if let Err(err) = res.compile() {
            println!("cargo:warning=Could not embed Windows icon: {err}");
        }
    }
}
