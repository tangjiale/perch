use serde::{Deserialize, Serialize};

fn default_true() -> bool {
    true
}

fn default_timeout_ms() -> u64 {
    30_000
}

fn default_api_key_in() -> String {
    "header".to_string()
}

fn default_auth_kind() -> String {
    "inherit".to_string()
}

fn default_body_kind() -> String {
    "none".to_string()
}

fn default_form_part_kind() -> String {
    "text".to_string()
}

fn default_method() -> String {
    "GET".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HttpKvItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HttpFormPart {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub value: String,
    #[serde(default = "default_form_part_kind")]
    pub kind: String,
    #[serde(default)]
    pub file_path: Option<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HttpAuth {
    /// inherit | none | bearer | basic | api_key | oauth2
    #[serde(default = "default_auth_kind")]
    pub kind: String,
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
    #[serde(default)]
    pub api_key_name: String,
    #[serde(default)]
    pub api_key_value: String,
    /// header | query
    #[serde(default = "default_api_key_in")]
    pub api_key_in: String,
    #[serde(default)]
    pub prefix: String,
}

impl Default for HttpAuth {
    fn default() -> Self {
        Self {
            kind: default_auth_kind(),
            token: String::new(),
            username: String::new(),
            password: String::new(),
            api_key_name: String::new(),
            api_key_value: String::new(),
            api_key_in: default_api_key_in(),
            prefix: String::new(),
        }
    }
}

impl HttpAuth {
    pub fn redacted(&self) -> Self {
        let mut copy = self.clone();
        if !copy.token.is_empty() {
            copy.token = String::new();
        }
        if !copy.password.is_empty() {
            copy.password = String::new();
        }
        if !copy.api_key_value.is_empty() {
            copy.api_key_value = String::new();
        }
        copy
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HttpBody {
    /// none | json | raw | form_urlencoded | multipart | binary
    #[serde(default = "default_body_kind")]
    pub kind: String,
    #[serde(default)]
    pub content_type: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub form_items: Vec<HttpKvItem>,
    #[serde(default)]
    pub multipart_items: Vec<HttpFormPart>,
    #[serde(default)]
    pub binary_path: Option<String>,
}

impl Default for HttpBody {
    fn default() -> Self {
        Self {
            kind: default_body_kind(),
            content_type: String::new(),
            text: String::new(),
            form_items: Vec::new(),
            multipart_items: Vec::new(),
            binary_path: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HttpAssertionRule {
    #[serde(default)]
    pub id: String,
    /// status | duration | header | json_path | body
    pub source: String,
    #[serde(default)]
    pub property: String,
    /// eq | neq | gt | lt | contains | exists | is_2xx
    pub operator: String,
    #[serde(default)]
    pub expected: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HttpAssertionResult {
    pub rule_id: String,
    pub label: String,
    pub passed: bool,
    pub actual: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HttpExtractRule {
    #[serde(default)]
    pub id: String,
    /// json_path | header
    pub source: String,
    #[serde(default)]
    pub property: String,
    #[serde(default)]
    pub target_var: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HttpExtractedVar {
    pub target_var: String,
    pub value: String,
    pub applied: bool,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HttpRequestOptions {
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u64,
    #[serde(default = "default_true")]
    pub follow_redirects: bool,
    #[serde(default = "default_true")]
    pub verify_tls: bool,
    #[serde(default)]
    pub proxy_url: Option<String>,
}

impl Default for HttpRequestOptions {
    fn default() -> Self {
        Self {
            timeout_ms: default_timeout_ms(),
            follow_redirects: true,
            verify_tls: true,
            proxy_url: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpCollection {
    pub id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub description: String,
    pub auth: HttpAuth,
    pub headers: Vec<HttpKvItem>,
    pub sort_order: i64,
    pub revision: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpCollectionInput {
    pub id: Option<String>,
    pub revision: Option<i64>,
    pub parent_id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub auth: HttpAuth,
    #[serde(default)]
    pub headers: Vec<HttpKvItem>,
    #[serde(default)]
    pub sort_order: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpSavedRequest {
    pub id: String,
    pub collection_id: Option<String>,
    pub name: String,
    pub method: String,
    pub url: String,
    pub params: Vec<HttpKvItem>,
    pub headers: Vec<HttpKvItem>,
    pub auth: HttpAuth,
    pub body: HttpBody,
    pub tests: Vec<HttpAssertionRule>,
    pub extracts: Vec<HttpExtractRule>,
    pub options: HttpRequestOptions,
    pub sort_order: i64,
    pub revision: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpSavedRequestInput {
    pub id: Option<String>,
    pub revision: Option<i64>,
    pub collection_id: Option<String>,
    pub name: String,
    #[serde(default = "default_method")]
    pub method: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub params: Vec<HttpKvItem>,
    #[serde(default)]
    pub headers: Vec<HttpKvItem>,
    #[serde(default)]
    pub auth: HttpAuth,
    #[serde(default)]
    pub body: HttpBody,
    #[serde(default)]
    pub tests: Vec<HttpAssertionRule>,
    #[serde(default)]
    pub extracts: Vec<HttpExtractRule>,
    #[serde(default)]
    pub options: HttpRequestOptions,
    #[serde(default)]
    pub sort_order: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpEnvVariable {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub secret: bool,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub has_secret: bool,
    #[serde(default)]
    pub keep_secret: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpEnvironment {
    pub id: String,
    pub name: String,
    pub is_global: bool,
    pub variables: Vec<HttpEnvVariable>,
    pub sort_order: i64,
    pub revision: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpEnvironmentInput {
    pub id: Option<String>,
    pub revision: Option<i64>,
    pub name: String,
    #[serde(default)]
    pub is_global: bool,
    #[serde(default)]
    pub variables: Vec<HttpEnvVariable>,
    #[serde(default)]
    pub sort_order: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpHistoryItem {
    pub id: String,
    pub method: String,
    pub url: String,
    pub request: HttpRequestSnapshot,
    pub status: Option<u16>,
    pub status_text: Option<String>,
    pub duration_ms: i64,
    pub response_bytes: i64,
    pub response_preview: String,
    pub starred: bool,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpRequestSnapshot {
    pub name: String,
    pub method: String,
    pub url: String,
    #[serde(default)]
    pub params: Vec<HttpKvItem>,
    #[serde(default)]
    pub headers: Vec<HttpKvItem>,
    #[serde(default)]
    pub auth: HttpAuth,
    #[serde(default)]
    pub body: HttpBody,
    #[serde(default)]
    pub tests: Vec<HttpAssertionRule>,
    #[serde(default)]
    pub extracts: Vec<HttpExtractRule>,
    #[serde(default)]
    pub options: HttpRequestOptions,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpWorkspaceState {
    pub collections: Vec<HttpCollection>,
    pub requests: Vec<HttpSavedRequest>,
    pub environments: Vec<HttpEnvironment>,
    pub history: Vec<HttpHistoryItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpImportCollectionNode {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub auth: HttpAuth,
    #[serde(default)]
    pub headers: Vec<HttpKvItem>,
    #[serde(default)]
    pub folders: Vec<HttpImportCollectionNode>,
    #[serde(default)]
    pub requests: Vec<HttpSavedRequestInput>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpImportPayload {
    pub collections: Vec<HttpImportCollectionNode>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpSendInput {
    pub request_id: String,
    pub saved_request_id: Option<String>,
    pub collection_id: Option<String>,
    pub environment_id: Option<String>,
    #[serde(default)]
    pub name: String,
    pub method: String,
    pub url: String,
    #[serde(default)]
    pub params: Vec<HttpKvItem>,
    #[serde(default)]
    pub headers: Vec<HttpKvItem>,
    #[serde(default)]
    pub auth: HttpAuth,
    #[serde(default)]
    pub body: HttpBody,
    #[serde(default)]
    pub tests: Vec<HttpAssertionRule>,
    #[serde(default)]
    pub extracts: Vec<HttpExtractRule>,
    #[serde(default)]
    pub options: HttpRequestOptions,
    #[serde(default = "default_true")]
    pub record_history: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpCookie {
    pub name: String,
    pub value: String,
    pub domain: Option<String>,
    pub path: Option<String>,
    pub expires: Option<String>,
    pub http_only: bool,
    pub secure: bool,
    pub same_site: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpSendResult {
    pub ok: bool,
    pub cancelled: bool,
    pub error: Option<String>,
    pub final_url: String,
    pub status: Option<u16>,
    pub status_text: String,
    pub duration_ms: i64,
    pub size_bytes: usize,
    pub headers: Vec<HttpKvItem>,
    pub cookies: Vec<HttpCookie>,
    pub content_type: String,
    pub body_text: String,
    pub body_truncated: bool,
    pub is_binary: bool,
    pub preview_image_data_url: Option<String>,
    pub assertion_results: Vec<HttpAssertionResult>,
    pub extracted_vars: Vec<HttpExtractedVar>,
    pub history_item: Option<HttpHistoryItem>,
    pub updated_environments: Option<Vec<HttpEnvironment>>,
}
