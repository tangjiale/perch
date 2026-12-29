use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use chrono::Utc;
use futures_util::StreamExt;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, SET_COOKIE};
use reqwest::multipart::{Form, Part};
use reqwest::{Method, Proxy};
use serde_json::Value;
use tokio_util::sync::CancellationToken;
use url::Url;
use uuid::Uuid;

use super::types::*;

const MAX_RESPONSE_BYTES: usize = 10 * 1024 * 1024;
const MAX_PREVIEW_TEXT_BYTES: usize = 2 * 1024 * 1024;
const MAX_PREVIEW_IMAGE_BYTES: usize = 4 * 1024 * 1024;

fn resolve_dynamic_or_var(token: &str, vars: &BTreeMap<String, String>) -> Option<String> {
    let key = token.trim();
    if let Some(val) = vars.get(key) {
        return Some(val.clone());
    }
    match key {
        "$timestamp" => Some(Utc::now().timestamp().to_string()),
        "$isoTimestamp" => Some(Utc::now().to_rfc3339()),
        "$uuid" | "$guid" => Some(Uuid::new_v4().to_string()),
        "$randomInt" => {
            let n = Utc::now().timestamp_subsec_nanos() % 1_000_000;
            Some(n.to_string())
        }
        _ => None,
    }
}

fn replace_delimited(input: &str, open: &str, close: &str, vars: &BTreeMap<String, String>) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find(open) {
        out.push_str(&rest[..start]);
        let after_open = &rest[start + open.len()..];
        if let Some(end) = after_open.find(close) {
            let key = &after_open[..end];
            if let Some(val) = resolve_dynamic_or_var(key, vars) {
                out.push_str(&val);
            } else {
                out.push_str(open);
                out.push_str(key);
                out.push_str(close);
            }
            rest = &after_open[end + close.len()..];
        } else {
            out.push_str(open);
            rest = after_open;
        }
    }
    out.push_str(rest);
    out
}

/// 同时支持 Hoppscotch `<<var>>` 与 Postman `{{var}}` 语法以及动态内置变量。
pub fn interpolate_vars(input: &str, vars: &BTreeMap<String, String>) -> String {
    if !input.contains("<<") && !input.contains("{{") {
        return input.to_string();
    }
    let pass1 = replace_delimited(input, "<<", ">>", vars);
    replace_delimited(&pass1, "{{", "}}", vars)
}

/// 轻量 JSONPath 求值：支持 `$.a.b[0].c`、`$['key']`、`$.items.length`。
pub fn eval_json_path(root: &Value, expr: &str) -> Option<Value> {
    let mut s = expr.trim();
    if s.is_empty() || s == "$" {
        return Some(root.clone());
    }
    if let Some(stripped) = s.strip_prefix('$') {
        s = stripped;
    }
    let mut cur = root;
    let bytes = s.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        match bytes[i] {
            b'.' => {
                i += 1;
                let start = i;
                while i < bytes.len() && bytes[i] != b'.' && bytes[i] != b'[' {
                    i += 1;
                }
                let key = s[start..i].trim();
                if key.is_empty() {
                    continue;
                }
                if key == "length" {
                    return match cur {
                        Value::Array(arr) => Some(Value::from(arr.len())),
                        Value::String(text) => Some(Value::from(text.chars().count())),
                        Value::Object(map) => Some(Value::from(map.len())),
                        _ => None,
                    };
                }
                cur = cur.get(key)?;
            }
            b'[' => {
                i += 1;
                let close_rel = s[i..].find(']')?;
                let inner = s[i..i + close_rel].trim();
                i += close_rel + 1;
                if (inner.starts_with('\'') && inner.ends_with('\''))
                    || (inner.starts_with('"') && inner.ends_with('"'))
                {
                    let key = &inner[1..inner.len() - 1];
                    cur = cur.get(key)?;
                } else {
                    let idx: usize = inner.parse().ok()?;
                    cur = cur.get(idx)?;
                }
            }
            _ => {
                let start = i;
                while i < bytes.len() && bytes[i] != b'.' && bytes[i] != b'[' {
                    i += 1;
                }
                let key = s[start..i].trim();
                if key.is_empty() {
                    continue;
                }
                if key == "length" {
                    return match cur {
                        Value::Array(arr) => Some(Value::from(arr.len())),
                        Value::String(text) => Some(Value::from(text.chars().count())),
                        Value::Object(map) => Some(Value::from(map.len())),
                        _ => None,
                    };
                }
                cur = cur.get(key)?;
            }
        }
    }
    Some(cur.clone())
}

fn value_to_plain_string(val: &Value) -> String {
    match val {
        Value::String(s) => s.clone(),
        Value::Null => "null".to_string(),
        other => other.to_string(),
    }
}

fn find_header_value<'a>(headers: &'a [HttpKvItem], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|h| h.key.eq_ignore_ascii_case(name.trim()))
        .map(|h| h.value.as_str())
}

pub fn evaluate_assertions(
    rules: &[HttpAssertionRule],
    status: u16,
    duration_ms: i64,
    headers: &[HttpKvItem],
    body_text: &str,
    parsed_json: Option<&Value>,
) -> Vec<HttpAssertionResult> {
    let mut results = Vec::new();
    for rule in rules {
        if !rule.enabled {
            continue;
        }
        let actual_opt: Option<String> = match rule.source.as_str() {
            "status" => Some(status.to_string()),
            "duration" => Some(duration_ms.to_string()),
            "header" => find_header_value(headers, &rule.property).map(str::to_string),
            "json_path" => parsed_json
                .and_then(|root| eval_json_path(root, &rule.property))
                .map(|v| value_to_plain_string(&v)),
            "body" => Some(body_text.to_string()),
            _ => None,
        };
        let label = if rule.property.trim().is_empty() {
            format!("{} {}", rule.source, rule.operator)
        } else {
            format!("{}({}) {}", rule.source, rule.property, rule.operator)
        };
        let passed = match rule.operator.as_str() {
            "is_2xx" => (200..300).contains(&status),
            "exists" => actual_opt.is_some(),
            "eq" => actual_opt
                .as_deref()
                .is_some_and(|a| a == rule.expected.trim()),
            "neq" => actual_opt
                .as_deref()
                .is_some_and(|a| a != rule.expected.trim()),
            "contains" => actual_opt
                .as_deref()
                .is_some_and(|a| a.contains(&rule.expected)),
            "gt" => match (
                actual_opt.as_deref().and_then(|a| a.parse::<f64>().ok()),
                rule.expected.trim().parse::<f64>().ok(),
            ) {
                (Some(a), Some(b)) => a > b,
                _ => false,
            },
            "lt" => match (
                actual_opt.as_deref().and_then(|a| a.parse::<f64>().ok()),
                rule.expected.trim().parse::<f64>().ok(),
            ) {
                (Some(a), Some(b)) => a < b,
                _ => false,
            },
            _ => false,
        };
        let actual_display = match actual_opt {
            Some(ref s) if s.chars().count() > 160 => {
                format!("{}…", s.chars().take(160).collect::<String>())
            }
            Some(s) => s,
            None => "（未找到）".to_string(),
        };
        let message = if passed {
            "断言通过".to_string()
        } else if rule.operator == "is_2xx" {
            format!("期望 2xx，实际 {status}")
        } else if rule.operator == "exists" {
            "目标字段不存在".to_string()
        } else {
            format!("期望 {} {}，实际 {}", rule.operator, rule.expected, actual_display)
        };
        results.push(HttpAssertionResult {
            rule_id: rule.id.clone(),
            label,
            passed,
            actual: actual_display,
            message,
        });
    }
    results
}

pub fn run_extractions(
    rules: &[HttpExtractRule],
    headers: &[HttpKvItem],
    parsed_json: Option<&Value>,
) -> Vec<HttpExtractedVar> {
    let mut out = Vec::new();
    for rule in rules {
        if !rule.enabled || rule.target_var.trim().is_empty() {
            continue;
        }
        let val = match rule.source.as_str() {
            "json_path" => parsed_json
                .and_then(|root| eval_json_path(root, &rule.property))
                .map(|v| value_to_plain_string(&v)),
            "header" => find_header_value(headers, &rule.property).map(str::to_string),
            _ => None,
        };
        if let Some(value) = val {
            out.push(HttpExtractedVar {
                target_var: rule.target_var.trim().to_string(),
                value,
                applied: false,
                message: "已提取".to_string(),
            });
        }
    }
    out
}

fn sniff_image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else {
        None
    }
}

fn parse_set_cookie_header(raw: &str) -> Option<HttpCookie> {
    let mut parts = raw.split(';');
    let first = parts.next()?.trim();
    let (name, value) = first.split_once('=')?;
    let mut cookie = HttpCookie {
        name: name.trim().to_string(),
        value: value.trim().to_string(),
        domain: None,
        path: None,
        expires: None,
        http_only: false,
        secure: false,
        same_site: None,
    };
    for attr in parts {
        let trimmed = attr.trim();
        if trimmed.eq_ignore_ascii_case("httponly") {
            cookie.http_only = true;
        } else if trimmed.eq_ignore_ascii_case("secure") {
            cookie.secure = true;
        } else if let Some((k, v)) = trimmed.split_once('=') {
            match k.trim().to_ascii_lowercase().as_str() {
                "domain" => cookie.domain = Some(v.trim().to_string()),
                "path" => cookie.path = Some(v.trim().to_string()),
                "expires" => cookie.expires = Some(v.trim().to_string()),
                "samesite" => cookie.same_site = Some(v.trim().to_string()),
                _ => {}
            }
        }
    }
    Some(cookie)
}

fn is_text_content_type(ct: &str) -> bool {
    let lower = ct.to_ascii_lowercase();
    lower.is_empty()
        || lower.starts_with("text/")
        || lower.contains("json")
        || lower.contains("xml")
        || lower.contains("javascript")
        || lower.contains("ecmascript")
        || lower.contains("x-www-form-urlencoded")
        || lower.contains("yaml")
        || lower.contains("csv")
}

fn failed_result(final_url: String, error: String, duration_ms: i64, cancelled: bool) -> HttpSendResult {
    HttpSendResult {
        ok: false,
        cancelled,
        error: Some(error),
        final_url,
        status: None,
        status_text: String::new(),
        duration_ms,
        size_bytes: 0,
        headers: Vec::new(),
        cookies: Vec::new(),
        content_type: String::new(),
        body_text: String::new(),
        body_truncated: false,
        is_binary: false,
        preview_image_data_url: None,
        assertion_results: Vec::new(),
        extracted_vars: Vec::new(),
        history_item: None,
        updated_environments: None,
    }
}

pub async fn execute_request(
    input: &HttpSendInput,
    inherited_auth: Option<&HttpAuth>,
    inherited_headers: &[HttpKvItem],
    vars: &BTreeMap<String, String>,
    cancel_token: CancellationToken,
) -> HttpSendResult {
    let started = Instant::now();
    let method_str = input.method.trim().to_ascii_uppercase();
    let method = match Method::from_bytes(method_str.as_bytes()) {
        Ok(m) => m,
        Err(_) => {
            return failed_result(
                input.url.clone(),
                format!("无效的 HTTP 方法：{method_str}"),
                0,
                false,
            )
        }
    };

    let raw_url = interpolate_vars(input.url.trim(), vars);
    let mut parsed_url = match Url::parse(&raw_url) {
        Ok(u) if matches!(u.scheme(), "http" | "https") && u.host_str().is_some() => u,
        _ => {
            return failed_result(
                raw_url,
                "请求地址无效，请输入完整的 http:// 或 https:// URL".into(),
                0,
                false,
            )
        }
    };

    let effective_auth = if input.auth.kind == "inherit" || input.auth.kind.is_empty() {
        inherited_auth.unwrap_or(&input.auth)
    } else {
        &input.auth
    };

    // 追加 Query 参数（保留 URL 原有查询参数）
    {
        let mut pairs = parsed_url.query_pairs_mut();
        for p in &input.params {
            if !p.enabled || p.key.trim().is_empty() {
                continue;
            }
            let k = interpolate_vars(p.key.trim(), vars);
            let v = interpolate_vars(&p.value, vars);
            pairs.append_pair(&k, &v);
        }
        if effective_auth.kind == "api_key" && effective_auth.api_key_in == "query" {
            let k = interpolate_vars(effective_auth.api_key_name.trim(), vars);
            let v = interpolate_vars(&effective_auth.api_key_value, vars);
            if !k.is_empty() {
                pairs.append_pair(&k, &v);
            }
        }
    }
    let final_url = parsed_url.to_string();

    // 构造 reqwest Client
    let timeout_ms = input.options.timeout_ms.clamp(1_000, 300_000);
    let redirect_policy = if input.options.follow_redirects {
        reqwest::redirect::Policy::limited(10)
    } else {
        reqwest::redirect::Policy::none()
    };
    let mut builder = reqwest::Client::builder()
        .timeout(Duration::from_millis(timeout_ms))
        .redirect(redirect_policy)
        .danger_accept_invalid_certs(!input.options.verify_tls);

    if let Some(proxy_raw) = input
        .options
        .proxy_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let proxy_url = interpolate_vars(proxy_raw, vars);
        match Proxy::all(&proxy_url) {
            Ok(p) => builder = builder.proxy(p),
            Err(e) => {
                return failed_result(
                    final_url,
                    format!("代理地址无效：{e}"),
                    started.elapsed().as_millis() as i64,
                    false,
                )
            }
        }
    }

    let client = match builder.build() {
        Ok(c) => c,
        Err(e) => {
            return failed_result(
                final_url,
                format!("初始化 HTTP 客户端失败：{e}"),
                started.elapsed().as_millis() as i64,
                false,
            )
        }
    };

    // 构造请求头（集合继承头 -> 请求头 -> 认证头 -> Body 默认 Content-Type）
    let mut header_map = HeaderMap::new();
    let mut apply_header = |k_raw: &str, v_raw: &str| -> Result<(), String> {
        let k = interpolate_vars(k_raw.trim(), vars);
        if k.is_empty() {
            return Ok(());
        }
        let v = interpolate_vars(v_raw, vars);
        let name = HeaderName::from_bytes(k.as_bytes())
            .map_err(|_| format!("无效的请求头名称：{k}"))?;
        let value =
            HeaderValue::from_str(&v).map_err(|_| format!("请求头 {k} 的值包含非法字符"))?;
        header_map.insert(name, value);
        Ok(())
    };

    for h in inherited_headers {
        if h.enabled {
            if let Err(e) = apply_header(&h.key, &h.value) {
                return failed_result(final_url, e, 0, false);
            }
        }
    }
    for h in &input.headers {
        if h.enabled {
            if let Err(e) = apply_header(&h.key, &h.value) {
                return failed_result(final_url, e, 0, false);
            }
        }
    }

    match effective_auth.kind.as_str() {
        "bearer" | "oauth2" => {
            let token = interpolate_vars(effective_auth.token.trim(), vars);
            if !token.is_empty() {
                let prefix = interpolate_vars(effective_auth.prefix.trim(), vars);
                let scheme = if prefix.is_empty() { "Bearer" } else { &prefix };
                if let Err(e) = apply_header("Authorization", &format!("{scheme} {token}")) {
                    return failed_result(final_url, e, 0, false);
                }
            }
        }
        "basic" => {
            let user = interpolate_vars(&effective_auth.username, vars);
            let pass = interpolate_vars(&effective_auth.password, vars);
            let encoded = BASE64.encode(format!("{user}:{pass}").as_bytes());
            if let Err(e) = apply_header("Authorization", &format!("Basic {encoded}")) {
                return failed_result(final_url, e, 0, false);
            }
        }
        "api_key" if effective_auth.api_key_in != "query" => {
            let name = interpolate_vars(effective_auth.api_key_name.trim(), vars);
            let val = interpolate_vars(&effective_auth.api_key_value, vars);
            if !name.is_empty() {
                if let Err(e) = apply_header(&name, &val) {
                    return failed_result(final_url, e, 0, false);
                }
            }
        }
        _ => {}
    }

    let mut req_builder = client.request(method, parsed_url);
    match input.body.kind.as_str() {
        "json" => {
            if !header_map.contains_key("content-type") {
                header_map.insert(
                    HeaderName::from_static("content-type"),
                    HeaderValue::from_static("application/json"),
                );
            }
            req_builder = req_builder.body(interpolate_vars(&input.body.text, vars));
        }
        "raw" => {
            if !header_map.contains_key("content-type") {
                let ct = if input.body.content_type.trim().is_empty() {
                    "text/plain"
                } else {
                    input.body.content_type.trim()
                };
                if let Ok(hv) = HeaderValue::from_str(ct) {
                    header_map.insert(HeaderName::from_static("content-type"), hv);
                }
            }
            req_builder = req_builder.body(interpolate_vars(&input.body.text, vars));
        }
        "form_urlencoded" => {
            let pairs: Vec<(String, String)> = input
                .body
                .form_items
                .iter()
                .filter(|item| item.enabled && !item.key.trim().is_empty())
                .map(|item| {
                    (
                        interpolate_vars(item.key.trim(), vars),
                        interpolate_vars(&item.value, vars),
                    )
                })
                .collect();
            req_builder = req_builder.form(&pairs);
        }
        "multipart" => {
            header_map.remove("content-type");
            let mut form = Form::new();
            for part in &input.body.multipart_items {
                if !part.enabled || part.key.trim().is_empty() {
                    continue;
                }
                let k = interpolate_vars(part.key.trim(), vars);
                if part.kind == "file" {
                    let Some(fp) = part.file_path.as_deref().filter(|s| !s.trim().is_empty()) else {
                        continue;
                    };
                    let bytes = match tokio::fs::read(fp).await {
                        Ok(b) => b,
                        Err(e) => {
                            return failed_result(
                                final_url,
                                format!("读取上传文件失败（{fp}）：{e}"),
                                started.elapsed().as_millis() as i64,
                                false,
                            )
                        }
                    };
                    let fname = Path::new(fp)
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("file")
                        .to_string();
                    form = form.part(k, Part::bytes(bytes).file_name(fname));
                } else {
                    form = form.text(k, interpolate_vars(&part.value, vars));
                }
            }
            req_builder = req_builder.multipart(form);
        }
        "binary" => {
            if let Some(fp) = input
                .body
                .binary_path
                .as_deref()
                .filter(|s| !s.trim().is_empty())
            {
                let bytes = match tokio::fs::read(fp).await {
                    Ok(b) => b,
                    Err(e) => {
                        return failed_result(
                            final_url,
                            format!("读取二进制请求体文件失败（{fp}）：{e}"),
                            started.elapsed().as_millis() as i64,
                            false,
                        )
                    }
                };
                if !header_map.contains_key("content-type") {
                    header_map.insert(
                        HeaderName::from_static("content-type"),
                        HeaderValue::from_static("application/octet-stream"),
                    );
                }
                req_builder = req_builder.body(bytes);
            }
        }
        _ => {}
    }

    req_builder = req_builder.headers(header_map);

    let send_fut = req_builder.send();
    let response = tokio::select! {
        _ = cancel_token.cancelled() => {
            return failed_result(final_url, "请求已取消".into(), started.elapsed().as_millis() as i64, true);
        }
        res = send_fut => match res {
            Ok(r) => r,
            Err(e) => {
                let msg = if e.is_timeout() {
                    format!("请求超时（>{timeout_ms}ms）")
                } else {
                    format!("请求失败：{e}")
                };
                return failed_result(final_url, msg, started.elapsed().as_millis() as i64, false);
            }
        }
    };

    let status_code = response.status();
    let status = status_code.as_u16();
    let status_text = status_code.canonical_reason().unwrap_or("").to_string();
    let response_final_url = response.url().to_string();

    let mut resp_headers = Vec::new();
    let mut cookies = Vec::new();
    let mut content_type = String::new();

    for (name, val) in response.headers() {
        let name_str = name.as_str().to_string();
        let val_str = val.to_str().unwrap_or("").to_string();
        if name == SET_COOKIE {
            if let Some(cookie) = parse_set_cookie_header(&val_str) {
                cookies.push(cookie);
            }
        }
        if name_str.eq_ignore_ascii_case("content-type") && content_type.is_empty() {
            content_type = val_str.clone();
        }
        resp_headers.push(HttpKvItem {
            id: format!("rh-{}", resp_headers.len()),
            key: name_str,
            value: val_str,
            description: String::new(),
            enabled: true,
        });
    }

    let mut body_bytes = Vec::new();
    let mut body_truncated = false;
    let mut stream = response.bytes_stream();
    loop {
        tokio::select! {
            _ = cancel_token.cancelled() => {
                return failed_result(response_final_url, "请求已取消".into(), started.elapsed().as_millis() as i64, true);
            }
            next = stream.next() => match next {
                Some(Ok(chunk)) => {
                    let remain = MAX_RESPONSE_BYTES.saturating_sub(body_bytes.len());
                    if chunk.len() > remain {
                        body_bytes.extend_from_slice(&chunk[..remain]);
                        body_truncated = true;
                        break;
                    }
                    body_bytes.extend_from_slice(&chunk);
                }
                Some(Err(e)) => {
                    return failed_result(response_final_url, format!("读取响应体失败：{e}"), started.elapsed().as_millis() as i64, false);
                }
                None => break,
            }
        }
    }

    let duration_ms = started.elapsed().as_millis() as i64;
    let size_bytes = body_bytes.len();
    let image_mime = sniff_image_mime(&body_bytes);
    let preview_image_data_url = match image_mime {
        Some(mime) if size_bytes <= MAX_PREVIEW_IMAGE_BYTES => {
            Some(format!("data:{mime};base64,{}", BASE64.encode(&body_bytes)))
        }
        _ => None,
    };
    let is_binary = image_mime.is_some()
        || (!is_text_content_type(&content_type) && std::str::from_utf8(&body_bytes).is_err());

    let body_text = if is_binary {
        format!("[二进制响应 · {size_bytes} 字节]")
    } else if body_bytes.len() > MAX_PREVIEW_TEXT_BYTES {
        body_truncated = true;
        String::from_utf8_lossy(&body_bytes[..MAX_PREVIEW_TEXT_BYTES]).to_string()
    } else {
        String::from_utf8_lossy(&body_bytes).to_string()
    };

    let parsed_json: Option<Value> = if !is_binary {
        serde_json::from_str::<Value>(&body_text).ok()
    } else {
        None
    };

    let assertion_results = evaluate_assertions(
        &input.tests,
        status,
        duration_ms,
        &resp_headers,
        &body_text,
        parsed_json.as_ref(),
    );
    let extracted_vars = run_extractions(&input.extracts, &resp_headers, parsed_json.as_ref());

    HttpSendResult {
        ok: true,
        cancelled: false,
        error: None,
        final_url: response_final_url,
        status: Some(status),
        status_text,
        duration_ms,
        size_bytes,
        headers: resp_headers,
        cookies,
        content_type,
        body_text,
        body_truncated,
        is_binary,
        preview_image_data_url,
        assertion_results,
        extracted_vars,
        history_item: None,
        updated_environments: None,
    }
}
