# 阶段 04：Header 合并与认证继承

运行验证：

```sh
cd /path/to/trove
cargo test --manifest-path src-tauri/Cargo.toml --test headers_auth
```

## 调用入口

- `draft::RequestDraft::from_collection` 合并集合默认 Header 与请求 Header，并保留请求认证与集合默认认证。
- `draft::RequestDraft::resolve` 解析 Header/变量后生成认证 Header。
- `draft::ResolvedRequest::header(name)` 提供大小写不敏感的 Header 查询，存储保持原始大小写。

## 已实现的行为

- Header 名大小写不敏感比较；有序列表保留重复 Header；disabled 项不进入发送集合；空值保留。
- 集合默认 Header 先于请求 Header；重复 Header 不去重。
- 无认证模式省略 `http.auth`，不生成认证 Header，也不删除手工 Authorization。
- `auth: inherit` 查找集合默认认证；集合没有认证时不生成 Header。
- Basic 使用 base64 编码 `username:password`；Bearer 自动添加 `Bearer ` 前缀；认证字段支持变量插值。
- API Key 支持 Header 或 Query 放置；Key 名、值支持变量插值；已有同名手工 Header/Query 参数优先。
- OAuth2 使用 `tokenConfig.id` 引用当前环境中的字符串 Token，或包含 `access_token` / `id_token` 字段的 Token 对象。支持 schema 中的 Header/Query 放置配置；`Authorization` Header 自动加 `Bearer `。
- Workspace 根 `config.clientCertificates` 支持按精确域名选择客户端证书；PEM 证书/私钥及 PKCS#12/PFX 均支持。相对路径以 Collection 根目录为基准，`disabled: true` 不加载证书。
- 手工 Authorization（任意大小写）优先于自动生成的认证 Header。
- OAuth2 自动获取/刷新 Token 尚未实现；`tokenConfig.id` 必须能在当前变量上下文解析。Digest 与 NTLM 当前保留为明确错误，加载阶段会阻止受影响请求。
- PEM 使用 reqwest 的 rustls identity；PKCS#12 使用 native-tls identity。证书按精确 hostname 匹配，不会发送给其他域名；证书文件错误只阻止匹配域名的请求。
- 文件夹级认证仍由加载阶段标记未支持并阻止子请求，避免误用凭证。

## 涉及的 Rust 概念

- 借用：`effective_auth` 返回请求或集合配置的借用引用，不复制配置。
- `base64::Engine` trait 调用静态编码器。
- `eq_ignore_ascii_case` 做大小写不敏感匹配。
- 迭代器查找与顺序保留；`Vec<(String, String)>` 作为可重复 Header 列表。
- 认证注入在 URL/Query 拼装前完成；mTLS 客户端按目标 hostname 选择，并在重定向时重新选择。

## 验证

- `cargo test --manifest-path src-tauri/Cargo.toml --test headers_auth --test collection_loading --test http_executor --test execution`：61 个测试通过。
- `cargo test --manifest-path src-tauri/Cargo.toml --lib http::tests`：3 个 mTLS PEM/PKCS#12 客户端选择与错误隔离测试通过。
