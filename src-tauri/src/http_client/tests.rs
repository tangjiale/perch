use std::collections::BTreeMap;

use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

use crate::storage::{Store, SCHEMA_VERSION};

use super::runner::{eval_json_path, evaluate_assertions, execute_request, interpolate_vars, run_extractions};
use super::store;
use super::types::*;

#[test]
fn interpolates_both_hoppscotch_and_postman_variables() {
    let mut vars = BTreeMap::new();
    vars.insert("baseUrl".into(), "https://api.example.com".into());
    vars.insert("token".into(), "secret-123".into());

    assert_eq!(
        interpolate_vars("<<baseUrl>>/v1/users?t={{token}}&missing=<<unknown>>", &vars),
        "https://api.example.com/v1/users?t=secret-123&missing=<<unknown>>"
    );

    for template in ["{{$uuid}}", "{{$guid}}"] {
        let id = uuid::Uuid::parse_str(&interpolate_vars(template, &vars)).unwrap();
        assert_eq!(id.get_version_num(), 4);
    }
    let with_dyn = interpolate_vars("id={{$uuid}}&ts=<<$timestamp>>&iso={{$isoTimestamp}}", &vars);
    assert!(!with_dyn.contains("{{$uuid}}"));
    assert!(!with_dyn.contains("<<$timestamp>>"));
    assert!(!with_dyn.contains("{{$isoTimestamp}}"));
}

#[test]
fn evaluates_json_path_assertions_and_extractions() {
    let body = json!({
        "code": 0,
        "data": {
            "token": "abc-xyz",
            "items": [
                { "id": 10, "name": "first" },
                { "id": 20, "name": "second" }
            ],
            "meta-info": { "ok": true }
        }
    });

    assert_eq!(eval_json_path(&body, "$.code"), Some(json!(0)));
    assert_eq!(eval_json_path(&body, "$.data.items[1].name"), Some(json!("second")));
    assert_eq!(eval_json_path(&body, "$.data.items.length"), Some(json!(2)));
    assert_eq!(eval_json_path(&body, "$.data['meta-info'].ok"), Some(json!(true)));
    assert_eq!(eval_json_path(&body, "$.data.missing"), None);

    let headers = vec![HttpKvItem {
        id: "h1".into(),
        key: "X-Trace-Id".into(),
        value: "trace-99".into(),
        description: String::new(),
        enabled: true,
    }];
    let rules = vec![
        HttpAssertionRule {
            id: "r1".into(),
            source: "status".into(),
            property: String::new(),
            operator: "is_2xx".into(),
            expected: String::new(),
            enabled: true,
        },
        HttpAssertionRule {
            id: "r2".into(),
            source: "json_path".into(),
            property: "$.data.items[0].id".into(),
            operator: "eq".into(),
            expected: "10".into(),
            enabled: true,
        },
        HttpAssertionRule {
            id: "r3".into(),
            source: "duration".into(),
            property: String::new(),
            operator: "lt".into(),
            expected: "100".into(),
            enabled: true,
        },
        HttpAssertionRule {
            id: "r4".into(),
            source: "header".into(),
            property: "x-trace-id".into(),
            operator: "contains".into(),
            expected: "99".into(),
            enabled: true,
        },
    ];
    let results = evaluate_assertions(&rules, 200, 42, &headers, &body.to_string(), Some(&body));
    assert_eq!(results.len(), 4);
    assert!(results.iter().all(|r| r.passed));

    let extract_rules = vec![
        HttpExtractRule {
            id: "e1".into(),
            source: "json_path".into(),
            property: "$.data.token".into(),
            target_var: "authToken".into(),
            enabled: true,
        },
        HttpExtractRule {
            id: "e2".into(),
            source: "header".into(),
            property: "X-Trace-Id".into(),
            target_var: "traceId".into(),
            enabled: true,
        },
    ];
    let extracted = run_extractions(&extract_rules, &headers, Some(&body));
    assert_eq!(extracted.len(), 2);
    assert_eq!(extracted[0].target_var, "authToken");
    assert_eq!(extracted[0].value, "abc-xyz");
    assert_eq!(extracted[1].value, "trace-99");
}

#[test]
fn persists_collections_requests_encrypted_secrets_and_inheritance() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open_at(dir.path().to_path_buf()).unwrap();

    let version: i64 = store
        .conn
        .lock()
        .unwrap()
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, SCHEMA_VERSION);

    let state = store::load_workspace_state(&store).unwrap();
    assert_eq!(state.environments.len(), 1);
    assert!(state.environments[0].is_global);

    // 保存根集合（带加密 Bearer Auth 与公共 Header）
    let root_col = store::save_collection(
        &store,
        HttpCollectionInput {
            id: None,
            revision: None,
            parent_id: None,
            name: "核心服务".into(),
            description: String::new(),
            auth: HttpAuth {
                kind: "bearer".into(),
                token: "super-secret-col-token".into(),
                ..Default::default()
            },
            headers: vec![HttpKvItem {
                id: "ch1".into(),
                key: "X-Tenant".into(),
                value: "acme".into(),
                description: String::new(),
                enabled: true,
            }],
            sort_order: 0,
        },
    )
    .unwrap();

    // 验证数据库中集合认证不是明文
    let raw_col_auth: String = store
        .conn
        .lock()
        .unwrap()
        .query_row(
            "SELECT auth_json FROM http_collections WHERE id=?1",
            [&root_col.id],
            |r| r.get(0),
        )
        .unwrap();
    assert!(!raw_col_auth.contains("super-secret-col-token"));
    let col_auth_envelope: serde_json::Value = serde_json::from_str(&raw_col_auth).unwrap();
    assert!(col_auth_envelope["encrypted"]
        .as_str()
        .is_some_and(|s| s.starts_with("perch:v1:")));

    // 乐观锁冲突检查
    let conflict = store::save_collection(
        &store,
        HttpCollectionInput {
            id: Some(root_col.id.clone()),
            revision: Some(99),
            parent_id: None,
            name: "冲突".into(),
            description: String::new(),
            auth: HttpAuth::default(),
            headers: Vec::new(),
            sort_order: 0,
        },
    );
    assert!(conflict.is_err());

    // 子文件夹继承父集合认证并追加 Header
    let child_col = store::save_collection(
        &store,
        HttpCollectionInput {
            id: None,
            revision: None,
            parent_id: Some(root_col.id.clone()),
            name: "用户模块".into(),
            description: String::new(),
            auth: HttpAuth::default(),
            headers: vec![HttpKvItem {
                id: "ch2".into(),
                key: "X-Module".into(),
                value: "users".into(),
                description: String::new(),
                enabled: true,
            }],
            sort_order: 0,
        },
    )
    .unwrap();

    let (inherited_auth, inherited_headers) =
        store::resolve_collection_chain(&store, Some(&child_col.id)).unwrap();
    assert_eq!(
        inherited_auth.as_ref().map(|a| a.token.as_str()),
        Some("super-secret-col-token")
    );
    assert_eq!(inherited_headers.len(), 2);
    assert_eq!(inherited_headers[0].key, "X-Tenant");
    assert_eq!(inherited_headers[1].key, "X-Module");

    // 环境变量加密与保留
    let env = store::save_environment(
        &store,
        HttpEnvironmentInput {
            id: None,
            revision: None,
            name: "测试环境".into(),
            is_global: false,
            variables: vec![
                HttpEnvVariable {
                    id: "v-url".into(),
                    key: "baseUrl".into(),
                    value: "http://127.0.0.1:8080".into(),
                    secret: false,
                    enabled: true,
                    has_secret: false,
                    keep_secret: false,
                },
                HttpEnvVariable {
                    id: "v-key".into(),
                    key: "apiKey".into(),
                    value: "my-hidden-key".into(),
                    secret: true,
                    enabled: true,
                    has_secret: false,
                    keep_secret: false,
                },
            ],
            sort_order: 1,
        },
    )
    .unwrap();
    assert_eq!(env.variables[1].value, "");
    assert!(env.variables[1].has_secret);

    let env_map = store::resolve_env_map(&store, Some(&env.id)).unwrap();
    assert_eq!(env_map.get("apiKey").map(String::as_str), Some("my-hidden-key"));

    // keep_secret = true 且 value 为空时保留原密文
    let env_updated = store::save_environment(
        &store,
        HttpEnvironmentInput {
            id: Some(env.id.clone()),
            revision: Some(env.revision),
            name: "测试环境-已更新".into(),
            is_global: false,
            variables: env.variables.clone(),
            sort_order: 1,
        },
    )
    .unwrap();
    assert!(env_updated.variables[1].has_secret);
    let env_map_after = store::resolve_env_map(&store, Some(&env.id)).unwrap();
    assert_eq!(env_map_after.get("apiKey").map(String::as_str), Some("my-hidden-key"));

    // 历史记录脱敏
    let hist = store::insert_history(
        &store,
        &HttpRequestSnapshot {
            name: "登录".into(),
            method: "POST".into(),
            url: "https://example.com/login".into(),
            params: Vec::new(),
            headers: Vec::new(),
            auth: HttpAuth {
                kind: "bearer".into(),
                token: "must-not-persist".into(),
                ..Default::default()
            },
            body: HttpBody::default(),
            tests: Vec::new(),
            extracts: Vec::new(),
            options: HttpRequestOptions::default(),
        },
        Some(200),
        Some("OK"),
        18,
        12,
        r#"{"ok":true}"#,
    )
    .unwrap();
    let raw_hist: String = store
        .conn
        .lock()
        .unwrap()
        .query_row("SELECT request_json FROM http_history WHERE id=?1", [&hist.id], |r| r.get(0))
        .unwrap();
    assert!(!raw_hist.contains("must-not-persist"));
    assert!(store::toggle_history_star(&store, &hist.id).unwrap());

    // 全局环境不可删除
    let global_id = state.environments[0].id.clone();
    assert!(store::delete_environment(&store, &global_id, state.environments[0].revision).is_err());
}

#[tokio::test]
async fn executes_real_http_requests_against_local_mock_server() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let server = tokio::spawn(async move {
        for _ in 0..2 {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 8192];
            let n = socket.read(&mut buf).await.unwrap();
            let req = String::from_utf8_lossy(&buf[..n]);
            let resp_body = if req.contains("POST /echo") {
                if !req.to_ascii_lowercase().contains("authorization: bearer tok-777") {
                    r#"{"ok":false,"err":"missing auth"}"#.to_string()
                } else {
                    r#"{"ok":true,"token":"next-token-999"}"#.to_string()
                }
            } else {
                r#"{"hello":"world"}"#.to_string()
            };
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nSet-Cookie: sid=xyz123; Path=/; HttpOnly\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                resp_body.len(),
                resp_body
            );
            socket.write_all(resp.as_bytes()).await.unwrap();
        }
    });

    let mut vars = BTreeMap::new();
    vars.insert("host".into(), format!("http://{addr}"));
    vars.insert("tok".into(), "tok-777".into());

    // 1. GET 测试 + Cookie 解析
    let get_res = execute_request(
        &HttpSendInput {
            request_id: "t1".into(),
            saved_request_id: None,
            collection_id: None,
            environment_id: None,
            name: "GET hello".into(),
            method: "GET".into(),
            url: "<<host>>/hello".into(),
            params: vec![HttpKvItem {
                id: "p1".into(),
                key: "q".into(),
                value: "1".into(),
                description: String::new(),
                enabled: true,
            }],
            headers: Vec::new(),
            auth: HttpAuth::default(),
            body: HttpBody::default(),
            tests: vec![HttpAssertionRule {
                id: "a1".into(),
                source: "json_path".into(),
                property: "$.hello".into(),
                operator: "eq".into(),
                expected: "world".into(),
                enabled: true,
            }],
            extracts: Vec::new(),
            options: HttpRequestOptions::default(),
            record_history: false,
        },
        None,
        &[],
        &vars,
        CancellationToken::new(),
    )
    .await;
    assert!(get_res.ok);
    assert_eq!(get_res.status, Some(200));
    assert_eq!(get_res.cookies.len(), 1);
    assert_eq!(get_res.cookies[0].name, "sid");
    assert!(get_res.cookies[0].http_only);
    assert!(get_res.assertion_results[0].passed);

    // 2. POST JSON + 继承 Bearer Auth + 提取变量
    let inherited_auth = HttpAuth {
        kind: "bearer".into(),
        token: "{{tok}}".into(),
        ..Default::default()
    };
    let post_res = execute_request(
        &HttpSendInput {
            request_id: "t2".into(),
            saved_request_id: None,
            collection_id: None,
            environment_id: None,
            name: "POST echo".into(),
            method: "POST".into(),
            url: "{{host}}/echo".into(),
            params: Vec::new(),
            headers: Vec::new(),
            auth: HttpAuth {
                kind: "inherit".into(),
                ..Default::default()
            },
            body: HttpBody {
                kind: "json".into(),
                text: r#"{"ping":true}"#.into(),
                ..Default::default()
            },
            tests: vec![HttpAssertionRule {
                id: "a2".into(),
                source: "json_path".into(),
                property: "$.ok".into(),
                operator: "eq".into(),
                expected: "true".into(),
                enabled: true,
            }],
            extracts: vec![HttpExtractRule {
                id: "e1".into(),
                source: "json_path".into(),
                property: "$.token".into(),
                target_var: "nextToken".into(),
                enabled: true,
            }],
            options: HttpRequestOptions::default(),
            record_history: false,
        },
        Some(&inherited_auth),
        &[],
        &vars,
        CancellationToken::new(),
    )
    .await;
    assert!(post_res.ok);
    assert!(post_res.assertion_results[0].passed);
    assert_eq!(post_res.extracted_vars.len(), 1);
    assert_eq!(post_res.extracted_vars[0].value, "next-token-999");

    // 3. 立即取消
    let cancel = CancellationToken::new();
    cancel.cancel();
    let cancel_res = execute_request(
        &HttpSendInput {
            request_id: "t3".into(),
            saved_request_id: None,
            collection_id: None,
            environment_id: None,
            name: "cancel".into(),
            method: "GET".into(),
            url: format!("http://{addr}/slow"),
            params: Vec::new(),
            headers: Vec::new(),
            auth: HttpAuth::default(),
            body: HttpBody::default(),
            tests: Vec::new(),
            extracts: Vec::new(),
            options: HttpRequestOptions::default(),
            record_history: false,
        },
        None,
        &[],
        &vars,
        cancel,
    )
    .await;
    assert!(cancel_res.cancelled);
    assert!(!cancel_res.ok);

    let _ = server.await;
}
