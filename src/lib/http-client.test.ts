import { describe, expect, it } from "vitest";
import {
  createEmptyRequest,
  evaluateJsonPathFilter,
  exportHoppscotchCollection,
  formatBulkKeyValues,
  generateCodeSnippet,
  parseBulkKeyValues,
  parseCurlCommand,
  parseImportDocument,
  syncParamsToUrl,
  syncUrlToParams,
  tokenizeJsonPretty,
} from "./http-client";

describe("http-client helpers", () => {
  it("解析多行 cURL 命令（方法、Header、Bearer、JSON Body、参数）", () => {
    const cmd = `curl -X POST 'https://api.example.com/v1/items?page=2&lang=zh' \\
      -H 'Authorization: Bearer tok-abc' \\
      -H 'X-Custom: hello' \\
      -d '{"name":"perch"}' -k`;
    const req = parseCurlCommand(cmd);
    expect(req.method).toBe("POST");
    expect(req.url).toBe("https://api.example.com/v1/items?page=2&lang=zh");
    expect(req.auth.kind).toBe("bearer");
    expect(req.auth.token).toBe("tok-abc");
    expect(req.headers.some((h) => h.key === "X-Custom" && h.value === "hello")).toBe(true);
    expect(req.body.kind).toBe("json");
    expect(req.body.text).toBe('{"name":"perch"}');
    expect(req.options.verifyTls).toBe(false);
    expect(req.params.map((p) => `${p.key}=${p.value}`)).toEqual(["page=2", "lang=zh"]);
  });

  it("URL 与查询参数双向同步且保留变量占位符", () => {
    const params = syncUrlToParams("https://api.example.com/list?token=<<jwt>>&a={{num}}", []);
    expect(params).toHaveLength(2);
    expect(params[0].value).toBe("<<jwt>>");
    expect(params[1].value).toBe("{{num}}");
    expect(syncParamsToUrl("https://api.example.com/list", params)).toBe(
      "https://api.example.com/list?token=<<jwt>>&a={{num}}",
    );
  });

  it("批量编辑解析与序列化支持注释禁用行", () => {
    const items = parseBulkKeyValues("Authorization: Bearer x\n// X-Debug: 1\nAccept: application/json");
    expect(items).toHaveLength(3);
    expect(items[1].enabled).toBe(false);
    expect(items[1].key).toBe("X-Debug");
    expect(formatBulkKeyValues(items)).toContain("// X-Debug: 1");
  });

  it("生成多语言代码片段", () => {
    const req = createEmptyRequest();
    req.method = "POST";
    req.url = "<<base>>/users";
    req.body.kind = "json";
    req.body.text = '{"ok":true}';
    const env = { base: "https://demo.local" };
    expect(generateCodeSnippet(req, "curl", env, true)).toContain("https://demo.local/users");
    expect(generateCodeSnippet(req, "js-fetch", env, true)).toContain("await fetch(");
    expect(generateCodeSnippet(req, "python-requests", env, true)).toContain("requests.request(");
    expect(generateCodeSnippet(req, "go-http", env, true)).toContain("http.NewRequest");
    expect(generateCodeSnippet(req, "rust-reqwest", env, true)).toContain("reqwest::Client");
    expect(generateCodeSnippet(req, "java-http", env, true)).toContain("HttpRequest.newBuilder()");
  });

  it("导入识别 Hoppscotch / Postman / OpenAPI 并导出脱敏 JSON", () => {
    const hopp = parseImportDocument(
      JSON.stringify({
        name: "示例集合",
        requests: [{ name: "健康检查", method: "GET", endpoint: "https://a.test/health" }],
      }),
    );
    expect(hopp.format).toBe("hoppscotch");
    expect(hopp.payload.collections[0].requests[0].url).toBe("https://a.test/health");

    const pm = parseImportDocument(
      JSON.stringify({
        info: { name: "PM", schema: "https://schema.getpostman.com/json/collection/v2.1.0/collection.json" },
        item: [{ name: "登录", request: { method: "POST", url: "https://a.test/login" } }],
      }),
    );
    expect(pm.format).toBe("postman");
    expect(pm.payload.collections[0].requests[0].method).toBe("POST");

    const oas = parseImportDocument(
      JSON.stringify({
        openapi: "3.0.0",
        info: { title: "Demo API" },
        servers: [{ url: "https://api.demo.test" }],
        paths: { "/users": { get: { tags: ["Users"], summary: "用户列表" } } },
      }),
    );
    expect(oas.format).toBe("openapi");
    expect(oas.payload.collections[0].folders[0].requests[0].url).toBe(
      "https://api.demo.test/users",
    );

    const exported = exportHoppscotchCollection(
      "c1",
      [
        {
          id: "c1",
          parentId: null,
          name: "测试",
          description: "",
          auth: { ...createEmptyRequest().auth, kind: "bearer", token: "secret-should-hide" },
          headers: [],
          sortOrder: 0,
          revision: 1,
          createdAt: 0,
          updatedAt: 0,
        },
      ],
      [],
    );
    expect(JSON.stringify(exported)).not.toContain("secret-should-hide");
  });

  it("JSONPath 过滤与安全 Token 高亮", () => {
    const sample = JSON.stringify({ data: { list: [{ name: "栖点" }] }, ok: true }, null, 2);
    expect(evaluateJsonPathFilter(sample, "$.data.list[0].name")).toBe('"栖点"');
    expect(evaluateJsonPathFilter(sample, "$.data.list.length")).toBe("1");
    const tokens = tokenizeJsonPretty(sample);
    expect(tokens.some((t) => t.type === "key")).toBe(true);
    expect(tokens.some((t) => t.type === "boolean" && t.text === "true")).toBe(true);
  });
});
