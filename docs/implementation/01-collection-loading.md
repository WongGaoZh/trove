# 阶段 01：集合加载与固定 Schema

运行验证：

```sh
cd /path/to/trove
cargo test --manifest-path src-tauri/Cargo.toml --test collection_loading
```

## 调用入口

`rust_api_client_lib::collection::load_collection(root)` 读取目录式集合，返回 `Collection`。加载失败使用 `LoadError`；单个文件的问题写入 `Collection::diagnostics()`，不终止其他文件的加载。

## 主要数据结构

- `Collection`：集合信息、集合默认配置、命名环境、文件夹树、按集合相对路径索引的请求，以及加载诊断。
- `Item`：`Folder`、`RequestRef` 或 `Unsupported`，用于界面展示和不受支持能力的定位。
- `Request`：请求元数据、方法、URL、Header、Query、正文、脚本、可执行状态和该请求的诊断。
- `Diagnostic`：文件路径、字段路径、类别、消息和是否阻止执行。

## 固定 Schema

`src-tauri/resources/opencollection-1.0.0.schema.json` 来自 OpenCollection 仓库提交 `39292cf101c791cad00ff06bc280cc440fe90fcc`，SHA-256 为 `2a6e466cbc2cf7d1a53b5a3eff3c9d7d8d175da4521c3bc8d278b52c3ec7b4d8`。Schema 通过 `include_str!` 编入二进制，运行时不需要网络或外部文件。

## 实现选择

- 解析 YAML 用 `serde_yaml_ng`，转换为 `serde_json::Value` 后用 `jsonschema` 校验。`jsonschema` 关闭默认的 HTTP/file 解析与 TLS 特性，只保留本地 `$ref` 校验。
- 请求、文件夹和环境文件分别使用 Schema 中对应的 `HttpRequest`、`Folder`、`Environment` 子 Schema；根文件使用完整集合 Schema。
- 未支持的可执行能力保守地阻止受影响请求执行，原始文件保持不变；文档、示例等非执行字段只记录诊断。

## 涉及的 Rust 概念

- 错误处理：`Result`、`thiserror`、带上下文的错误与可恢复诊断分开。
- 所有权与借用：目录扫描时构建树并把请求移入索引；诊断克隆给请求和集合两处视图。
- 生命周期：`resolve_request` 借用集合返回请求引用。
- 静态初始化：`OnceLock` 缓存编译后的 Schema 校验器。
- 路径处理：`Path`/`PathBuf`、集合相对路径规范化与根外路径拒绝。
