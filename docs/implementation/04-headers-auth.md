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
- Basic 使用 base64 编码 `username:password`；Bearer 存原始 Token 并自动添加 `Bearer ` 前缀；认证字段支持变量插值。
- 手工 Authorization（任意大小写）优先于自动生成的认证 Header。
- OAuth2、API Key 等首版未支持类型返回明确错误；加载阶段已阻止受影响请求执行。
- 文件夹级认证由加载阶段标记未支持并阻止子请求，避免误用凭证。

## 涉及的 Rust 概念

- 借用：`effective_auth` 返回请求或集合配置的借用引用，不复制配置。
- `base64::Engine` trait 调用静态编码器。
- `eq_ignore_ascii_case` 做大小写不敏感匹配。
- 迭代器查找与顺序保留；`Vec<(String, String)>` 作为可重复 Header 列表。
