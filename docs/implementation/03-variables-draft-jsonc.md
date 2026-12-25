# 阶段 03：变量、请求草稿与 JSONC

运行验证：

```sh
cd /path/to/trove
cargo test --manifest-path src-tauri/Cargo.toml --test variables_draft
```

## 调用入口

- `variables::VariableContext`：按优先级保存六层变量并提供 `interpolate`、`resolve_value`、`get_env_var`、`get_request_var`。
- `draft::RequestDraft`：保留占位符的请求草稿；`from_collection` 合并集合默认 Header 与请求 Header；`resolve` 生成发送前值。
- `draft::render_jsonc`：把 JSONC 正文渲染为标准 JSON 字符串。

## 已实现的行为

- 优先级：请求临时变量 → 环境会话 → 环境私有 → 环境文件 → 请求文件 → 集合默认。
- `VariableContext::entries` 按同一优先级列出有效变量（同名取最高层，名称排序），并标注 Environment、Request 或 Collection 来源；供界面悬停提示使用。
- Tauri 命令 `get_variables` 合并请求文件、环境文件、Keychain/私有值与调度器已提交的会话变量，返回解析后的文本值；`secret: true` 的变量只返回 `secret: true`，不返回明文。
- 空字符串与不存在区分；缺失变量报错；循环引用给出链路；递归展开最多 8 层。
- 数字、布尔、null 可插值为文本；对象/数组不是标量，普通插值报错。
- 只有 `{{process.env.NAME}}` 会从集合根目录 `.env` 解析变量；裸写 `process.env.NAME` 不触发读取，也不回退到进程环境。`.env` 仅作读取，符号链接会被拒绝。
- `.env` 中只有被上述占位符明确引用的名称会进入变量上下文。workspace 环境里的显式引用会在构造上下文时解析，因此 `getEnvVar` 可直接返回解析值；集合环境只补 workspace 未声明的 `omp-saml-*` 变量，workspace 已声明项优先。
- URL、Header、Query 使用普通字符串插值，不套 JSON 转义；保留顺序、重复项、空值与 disabled 过滤。
- JSONC 扫描器区分字符串、行注释、块注释和占位符：字符串内注释保留，字符串外注释移除；字符串内占位符做 JSON 转义；值位置占位符序列化为完整 JSON 值；大整数字面量不被重新序列化。
- 正文只支持首版 JSON 与文本，其他类型返回明确错误（表单/文件在 12 实现）。
- JSON 正文为空或只含空白时发送空请求体；非空内容仍按 JSONC 校验。
- 集合默认 Header 先于请求 Header 进入草稿，重复 Header 不去重。

## 涉及的 Rust 概念

- `BTreeMap` 分层查找与优先级；`Option<&Value>` 借用返回。
- 递归展开与 `&mut Vec<String>` 调用栈；借用期间递归的可变借用边界。
- `thiserror` 错误枚举与 `From` 转换；`PartialEq` 用于行为断言。
- 按字节扫描 UTF-8 文本，按字符边界前进；行列号计算。
- `serde_json` 只用于校验，返回原始渲染字符串以保留数字字面量。
