use serde_json::{json, Value};
use std::time::Duration;
use tauri::Manager;
use tokio::io::AsyncWriteExt;

const REPO: &str = match option_env!("GITHUB_REPOSITORY") {
    Some(repo) => repo,
    None => "tangjiale/perch",
};

fn assets(release: &Value, repo: &str) -> Option<Value> {
    let tag = release["tag_name"].as_str()?;
    let version = tag.strip_prefix('v')?;
    let parts: Vec<_> = version.split('.').collect();
    if parts.len() != 3
        || parts
            .iter()
            .any(|s| s.parse::<u32>().is_err() || !s.bytes().all(|c| c.is_ascii_digit()))
        || release["draft"] != false
        || release["prerelease"] != false
    {
        return None;
    }
    let files = release["assets"].as_array()?;
    // 只匹配本次查询到的正式版，旧文件名仅在同一个 Release 内兼容。
    let url = |names: &[String]| {
        names
            .iter()
            .find(|name| {
                files.iter().any(|a| {
                    a["name"].as_str() == Some(name.as_str())
                        && a["state"] == "uploaded"
                        && a["size"].as_u64().unwrap_or(0) > 0
                })
            })
            .map(|name| format!("https://github.com/{repo}/releases/download/{tag}/{name}"))
    };
    let apk = url(&[
        format!("Perch_{version}.apk"),
        format!("Perch_{version}_arm64-v8a.apk"),
        "Perch_arm64-v8a.apk".into(),
    ]);
    let ipa = url(&[
        format!("Perch_{version}_unsigned.ipa"),
        "Perch_unsigned.ipa".into(),
    ]);
    (apk.is_some() || ipa.is_some()).then(|| json!({"version":version,"apk":apk,"ipa":ipa}))
}

#[tauri::command]
pub async fn latest_mobile_release() -> Result<Value, String> {
    assets(&fetch_latest().await?, REPO).ok_or_else(|| "GitHub 最新正式版暂未提供手机安装包".into())
}

async fn fetch_latest() -> Result<Value, String> {
    let mut response = reqwest::Client::builder()
        .user_agent("Perch-Mobile-Releases")
        .timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| "初始化失败")?
        .get(format!(
            "https://api.github.com/repos/{REPO}/releases/latest"
        ))
        .header(reqwest::header::CACHE_CONTROL, "no-cache")
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|_| "无法查询 GitHub 版本，请稍后重试")?;
    let mut body = Vec::new();
    while let Some(bytes) = response.chunk().await.map_err(|_| "版本信息读取失败")? {
        if body.len() + bytes.len() > 8 * 1024 * 1024 {
            return Err("版本信息过大".into());
        }
        body.extend_from_slice(&bytes);
    }
    let release: Value = serde_json::from_slice(&body).map_err(|_| "版本信息无效")?;
    Ok(release)
}

fn save_package(
    path: tempfile::TempPath,
    desktop: &std::path::Path,
    stem: &str,
    ext: &str,
) -> Result<String, String> {
    // 只在下载完整后生成最终文件，重复下载不能覆盖用户已有的文件。
    let mut path = path;
    for i in 0..1000 {
        let name = if i == 0 {
            format!("{stem}.{ext}")
        } else {
            format!("{stem} ({i}).{ext}")
        };
        match path.persist_noclobber(desktop.join(&name)) {
            Ok(()) => return Ok(name),
            Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => path = e.path,
            Err(_) => return Err("无法保存到桌面，请检查桌面访问权限".into()),
        }
    }
    Err("桌面同名文件过多".into())
}

#[tauri::command]
pub async fn download_mobile_package(
    app: tauri::AppHandle,
    platform: String,
) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    let suffix = match platform.as_str() {
        "apk" => "",
        "ipa" => "_unsigned",
        _ => return Err("不支持的安装包类型".into()),
    };
    let desktop = app.path().desktop_dir().map_err(|_| "找不到桌面目录")?;
    let release = fetch_latest().await?;
    let info = assets(&release, REPO).ok_or("最新正式版暂无安装包")?;
    let url = info[&platform].as_str().ok_or("最新正式版暂无此安装包")?;
    let version = info["version"].as_str().ok_or("版本号无效")?;
    let name = url.rsplit('/').next().ok_or("安装包地址无效")?;
    let file = release["assets"]
        .as_array()
        .and_then(|list| list.iter().find(|a| a["name"] == name))
        .ok_or("安装包不存在")?;
    let size = file["size"]
        .as_u64()
        .filter(|n| *n <= 512 * 1024 * 1024)
        .ok_or("安装包大小异常")?;
    let mut response = reqwest::Client::builder()
        .https_only(true)
        .timeout(Duration::from_secs(180))
        .build()
        .map_err(|_| "初始化下载失败")?
        .get(url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|_| "下载失败，请检查 GitHub 连接")?;
    let (handle, path) = tempfile::NamedTempFile::new_in(&desktop)
        .map_err(|_| "无法写入桌面，请检查权限")?
        .into_parts();
    let mut output = tokio::fs::File::from_std(handle);
    let mut written = 0;
    let mut hash = Sha256::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| "下载中断，请重试")? {
        written += chunk.len() as u64;
        if written > size {
            return Err("安装包大小不符，请刷新后重试".into());
        }
        hash.update(&chunk);
        output
            .write_all(&chunk)
            .await
            .map_err(|_| "写入失败，请检查磁盘空间")?;
    }
    output.flush().await.map_err(|_| "保存安装包失败")?;
    drop(output);
    if written != size
        || file["digest"]
            .as_str()
            .is_some_and(|d| d != format!("sha256:{:x}", hash.finalize()))
    {
        return Err("安装包校验失败，请刷新后重试".into());
    }
    save_package(
        path,
        &desktop,
        &format!("Perch_{version}{suffix}"),
        &platform,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_download_preserves_existing_files() {
        let dir = tempfile::tempdir().unwrap();
        let desktop = dir.path();
        std::fs::write(desktop.join("Perch.apk"), b"old").unwrap();
        let temp = tempfile::NamedTempFile::new_in(desktop).unwrap();
        std::fs::write(temp.path(), b"new").unwrap();
        let name = save_package(temp.into_temp_path(), desktop, "Perch", "apk").unwrap();
        assert_eq!(name, "Perch (1).apk");
        assert_eq!(std::fs::read(desktop.join(name)).unwrap(), b"new");
        assert_eq!(std::fs::read(desktop.join("Perch.apk")).unwrap(), b"old");
    }

    #[test]
    fn links_follow_latest_across_tags() {
        let mut release = json!({"tag_name":"v1.2.3","draft":false,"prerelease":false,"assets":[
            {"name":"Perch_arm64-v8a.apk","state":"uploaded","size":12},
            {"name":"Perch_1.2.3.apk","state":"uploaded","size":12,"browser_download_url":"https://example.org/bad"},
            {"name":"Perch_1.2.3_unsigned.ipa","state":"uploaded","size":10}
        ]});
        let a = assets(&release, "org/app").unwrap();
        assert_eq!(
            a["apk"],
            "https://github.com/org/app/releases/download/v1.2.3/Perch_1.2.3.apk"
        );
        assert_eq!(
            a["ipa"],
            "https://github.com/org/app/releases/download/v1.2.3/Perch_1.2.3_unsigned.ipa"
        );
        release["tag_name"] = json!("v1.2.4");
        assert_eq!(
            assets(&release, "org/app").unwrap()["apk"],
            "https://github.com/org/app/releases/download/v1.2.4/Perch_arm64-v8a.apk"
        );
        release["prerelease"] = json!(true);
        assert!(assets(&release, "org/app").is_none());
    }

    #[test]
    fn missing_packages_never_fall_back_to_pinned_versions() {
        let mut release = json!({"tag_name":"v1.2.3","draft":false,"prerelease":false,"assets":[
            {"name":"Perch_1.2.2.apk","state":"uploaded","size":12},
            {"name":"Perch_unsigned.ipa","state":"uploaded","size":0}
        ]});
        assert!(assets(&release, "org/app").is_none());
        release["assets"][1]["size"] = json!(8);
        assert!(assets(&release, "org/app").unwrap()["apk"].is_null());
    }
}
