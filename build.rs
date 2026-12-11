fn main() {
    println!("cargo:rerun-if-changed=packaging/windows/zagi-call.rc");
    println!("cargo:rerun-if-changed=assets/zagi-call.ico");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("packaging/windows/zagi-call.rc", embed_resource::NONE)
            .manifest_optional()
            .unwrap();
    }

    #[cfg(target_os = "linux")]
    {
        use std::path::Path;
        // On Fedora/RHEL systems without `libxkbcommon-x11-devel`, the runtime shared object
        // `/usr/lib64/libxkbcommon-x11.so.0` is present while the unversioned `.so` linker symlink
        // is missing. Expose a local symlink in `OUT_DIR` so `-lxkbcommon-x11` resolves cleanly
        // without requiring root or modifying system directories.
        let candidates = [
            "/usr/lib64/libxkbcommon-x11.so.0",
            "/usr/lib/x86_64-linux-gnu/libxkbcommon-x11.so.0",
            "/usr/lib/libxkbcommon-x11.so.0",
        ];
        let has_unversioned = [
            "/usr/lib64/libxkbcommon-x11.so",
            "/usr/lib/x86_64-linux-gnu/libxkbcommon-x11.so",
            "/usr/lib/libxkbcommon-x11.so",
        ]
        .iter()
        .any(|p| Path::new(p).exists());

        if !has_unversioned {
            if let Some(target) = candidates.iter().find(|p| Path::new(p).exists()) {
                if let Ok(out_dir) = std::env::var("OUT_DIR") {
                    let link_path = Path::new(&out_dir).join("libxkbcommon-x11.so");
                    let _ = std::fs::remove_file(&link_path);
                    #[cfg(unix)]
                    if std::os::unix::fs::symlink(target, &link_path).is_ok() {
                        println!("cargo:rustc-link-search=native={out_dir}");
                    }
                }
            }
        }
    }
}
