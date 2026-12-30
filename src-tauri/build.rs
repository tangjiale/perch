fn main() {
    // Tauri 会再次复制资源；JRE 的只读许可文件需要允许覆盖构建缓存。
    if let Some(profile) = std::env::var_os("OUT_DIR")
        .map(std::path::PathBuf::from)
        .and_then(|p| p.ancestors().nth(3).map(std::path::Path::to_path_buf))
    {
        prepare_resource_cache(&profile.join("resources/parser")).expect("无法准备解析器构建缓存");
    }
    // Tauri 默认只给主程序加清单，库测试也需要 Common Controls v6。
    println!("cargo:rerun-if-env-changed=PERCH_LIB_TEST");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        compile_mac_notch_hud();
    }
    if std::env::var("PERCH_LIB_TEST").as_deref() == Ok("1")
        && std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        let manifest = std::env::current_dir()
            .unwrap()
            .join("windows-test.manifest");
        println!("cargo:rerun-if-changed=windows-test.manifest");
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", manifest.display());
    }
    tauri_build::build()
}

fn compile_mac_notch_hud() {
    let manifest_dir = std::env::current_dir().expect("无法获取 src-tauri 目录");
    let src = manifest_dir.join("macos/notch_hud.m");
    println!("cargo:rerun-if-changed={}", src.display());
    if !src.exists() {
        panic!("缺少 macOS 灵动岛原生源文件：{}", src.display());
    }
    let out_dir = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("缺少 OUT_DIR"));
    let obj = out_dir.join("notch_hud.o");
    let lib = out_dir.join("libperch_notch_hud.a");
    let arch = match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        Ok("x86_64") => "x86_64",
        _ => "arm64",
    };

    let status = std::process::Command::new("clang")
        .args([
            "-fobjc-arc",
            "-O2",
            "-mmacosx-version-min=11.0",
            "-arch",
            arch,
            "-c",
        ])
        .arg(&src)
        .arg("-o")
        .arg(&obj)
        .status()
        .expect("无法调用 clang 编译 macOS 灵动岛 HUD");
    if !status.success() {
        panic!("编译 macos/notch_hud.m 失败");
    }

    let ar_status = std::process::Command::new("ar")
        .args(["crs"])
        .arg(&lib)
        .arg(&obj)
        .status()
        .expect("无法调用 ar 打包 libperch_notch_hud.a");
    if !ar_status.success() {
        panic!("打包 libperch_notch_hud.a 失败");
    }

    println!("cargo:rustc-link-search=native={}", out_dir.display());
    println!("cargo:rustc-link-lib=static=perch_notch_hud");
    println!("cargo:rustc-link-lib=framework=AppKit");
    println!("cargo:rustc-link-lib=framework=QuartzCore");
}

fn prepare_resource_cache(path: &std::path::Path) -> std::io::Result<()> {
    if !path.exists() {
        return Ok(());
    }
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            prepare_resource_cache(&entry.path())?;
        } else if kind.is_file() {
            let mut permissions = entry.metadata()?.permissions();
            if permissions.readonly() {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    permissions.set_mode(permissions.mode() | 0o200);
                }
                #[cfg(not(unix))]
                #[allow(clippy::permissions_set_readonly_false)]
                permissions.set_readonly(false);
                std::fs::set_permissions(entry.path(), permissions)?;
            }
        }
    }
    Ok(())
}
