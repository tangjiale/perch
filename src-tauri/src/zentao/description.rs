//! 核对禅道 22.0 展开附件和裸链接后的执行描述，保留其他内容的冲突检查。
use super::*;

fn source_key(base: &str, source: &str) -> Option<String> {
    if let Some(inner) = super::media::attachment_placeholder(source) {
        let (id, ext) = inner.split_once('.')?;
        remote_id(&json!(id)).ok()?;
        return Some(format!("{id}.{ext}"));
    }
    let root = endpoint(base, "").ok()?;
    let url = root.join(&source.replace("&amp;", "&")).ok()?;
    if url.origin() != root.origin()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    let relative = url.path().strip_prefix(root.path())?;
    if let Some(name) = relative.strip_prefix("file-read-") {
        if url.query().is_some() {
            return None;
        }
        let (id, ext) = name.split_once('.')?;
        remote_id(&json!(id)).ok()?;
        return Some(format!("{id}.{ext}"));
    }
    if relative != "index.php" && !relative.is_empty() {
        return None;
    }
    let pairs: Vec<_> = url.query_pairs().collect();
    let mut values = HashMap::new();
    for (key, value) in pairs {
        if !["m", "f", "fileID", "t"].contains(&key.as_ref()) || values.insert(key, value).is_some()
        {
            return None;
        }
    }
    if values.get("m")?.as_ref() != "file" || values.get("f")?.as_ref() != "read" {
        return None;
    }
    let id = values.get("fileID")?;
    remote_id(&json!(id)).ok()?;
    Some(format!("{id}.{}", values.get("t")?))
}

fn normalized(base: &str, html: &str) -> String {
    const IMAGE_SIZE_HANDLER: &str = " onload=\"setImageSize(this,0)\"";
    const SRC: &str = " src=\"";
    let mut result = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(start) = rest.find(SRC) {
        let (prefix, source) = rest.split_at(start);
        let Some((source, suffix)) = source[SRC.len()..].split_once('"') else {
            break;
        };
        if let Some(key) = source_key(base, source) {
            // 执行详情的 GET 会为站内附件加入这个图片尺寸回调，PUT 不会。
            let prefix = if prefix
                .rsplit_once('<')
                .is_some_and(|(_, tag)| tag.starts_with("img "))
            {
                prefix.strip_suffix(IMAGE_SIZE_HANDLER).unwrap_or(prefix)
            } else {
                prefix
            };
            result.push_str(prefix);
            result.push_str(SRC);
            result.push('{');
            result.push_str(&key);
            result.push('}');
        } else {
            result.push_str(prefix);
            result.push_str(SRC);
            result.push_str(source);
        }
        result.push('"');
        rest = suffix;
    }
    result.push_str(rest);
    result
}

// file::replaceImgURL 只为裸网址加上这个固定包装，href 和显示文字完全相同。
fn generated_link(html: &str) -> Option<(&str, &str)> {
    let (url, rest) = html
        .strip_prefix("<a href=\"")?
        .split_once("\" target=\"_blank\">")?;
    let (scheme, address) = url.split_once("://")?;
    if !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
        || address.is_empty()
        || !address
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_=?./&-%;".contains(&byte))
    {
        return None;
    }
    let rest = rest.strip_prefix(url)?.strip_prefix("</a>")?;
    Some((url, rest))
}

fn same_except_generated_links(mut actual: &str, mut expected: &str) -> bool {
    loop {
        if actual == expected {
            return true;
        }
        let common = actual
            .bytes()
            .zip(expected.bytes())
            .take_while(|(a, b)| a == b)
            .count();
        let (Some(a), Some(b)) = (actual.get(common..), expected.get(common..)) else {
            return false;
        };
        if let Some((url, rest)) = generated_link(a) {
            let Some(other) = b.strip_prefix(url) else {
                return false;
            };
            (actual, expected) = (rest, other);
        } else if let Some((url, rest)) = generated_link(b) {
            let Some(other) = a.strip_prefix(url) else {
                return false;
            };
            (actual, expected) = (other, rest);
        } else {
            return false;
        }
    }
}

pub(super) fn field_matches(base: &str, field: &str, actual: &Value, expected: &Value) -> bool {
    if actual == expected {
        return true;
    }
    if field != "desc" {
        return false;
    }
    match (actual.as_str(), expected.as_str()) {
        (Some(actual), Some(expected)) => {
            same_except_generated_links(&normalized(base, actual), &normalized(base, expected))
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn description_accepts_only_same_site_image_expansion() {
        let base = "https://example.test/zentao";
        let raw = json!(r#"<p>原文</p><img src="{708.png}" width="240" />"#);
        for source in [
            "%7B708.png%7D",
            "/zentao/file-read-708.png",
            "https://example.test/zentao/file-read-708.png",
            "index.php?m=file&amp;f=read&amp;fileID=708&amp;t=png",
        ] {
            let expanded = json!(format!(r#"<p>原文</p><img src="{source}" width="240" />"#));
            assert!(field_matches(base, "desc", &raw, &expanded));
            assert!(field_matches(base, "desc", &expanded, &raw));
        }
        for source in [
            "%7B709.png%7D",
            "%7B708.jpg%7D",
            "https://evil.test/zentao/file-read-708.png",
            "/other/file-read-708.png",
            "/zentao/file-read-709.png",
            "/zentao/file-read-708.jpg",
            "/zentao/file-read-708.png?download=1",
            "index.php?m=file&f=delete&fileID=708&t=png",
        ] {
            let changed = json!(format!(r#"<p>原文</p><img src="{source}" width="240" />"#));
            assert!(!field_matches(base, "desc", &raw, &changed), "{source}");
        }
        for changed in [
            r#"<p>新正文</p><img src="{708.png}" width="240" />"#,
            r#"<p>原文</p><img src="{708.png}" width="480" />"#,
            r#"<p>原文</p><img onload="other()" src="/zentao/file-read-708.png" width="240" />"#,
            r#"<p>原文</p>"#,
        ] {
            assert!(!field_matches(base, "desc", &raw, &json!(changed)));
        }
        assert!(!field_matches(base, "name", &json!("a"), &json!("b")));
        assert!(!field_matches(base, "desc", &Value::Null, &json!("")));
    }

    #[test]
    fn unexpected_link_text_destination_or_attributes_do_not_match() {
        let base = "https://example.test/zentao";
        let raw = json!("<p>https://docs.example.test/plan</p>");
        for changed in [
            r#"<p><a href="https://docs.example.test/other" target="_blank">https://docs.example.test/plan</a></p>"#,
            r#"<p><a href="https://docs.example.test/plan" target="_blank">旧链接</a></p>"#,
            r#"<p><a href="https://docs.example.test/plan" target="_blank" rel="nofollow">https://docs.example.test/plan</a></p>"#,
            r#"<p><a href="https://docs.example.test/plan" target="_blank">https://docs.example.test/plan</a>变更</p>"#,
        ] {
            assert!(!field_matches(base, "desc", &json!(changed), &raw));
        }
    }
}
