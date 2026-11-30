# 阶段 02：YAML 保真往返验证

运行验证：

```sh
cd /path/to/trove
pnpm test
cargo test --manifest-path src-tauri/Cargo.toml --test yaml_roundtrip
```

完整验证还需要先执行 `pnpm install`，前端测试使用 `yaml@2`，Rust 测试读取同一份夹具。

## 验证结果

- 夹具 `fixtures/yaml-roundtrip/request.yml` 包含顶部注释、行内注释、JSONC 注释、多行 JSON 正文、多行脚本、带引号字符串和未知字段。
- `updateRequestName` 使用 `yaml@2` 的 Document API 与 `keepSourceTokens`，只调用 `setIn(["info","name"], ...)`。
- 输出 `fixtures/yaml-roundtrip/request.edited.yml` 与输入逐行比较，只有 `name` 一行变化；注释、未知字段、正文和脚本字符串保持不变。
- Rust 使用 `serde_yaml_ng` 解析编辑后的同一文件，确认名称更新、正文/脚本/未知字段语义不变；集合加载器也能读取该文件并解析出请求。
- 两次解析前后文件字节完全一致，证明验证过程没有把反序列化结果写回源文件。
- 无效 YAML 由 Document API 报告行号与列号，`updateRequestName` 抛错且不返回可写文本；调用方测试确认磁盘原文逐字节不变。
- 结论：后续表单保存与源码编辑可以依赖 Document API 的保真编辑路线；保存仍需在 16 中实现临时文件与原子替换、外部变更冲突处理。

## 调用入口

- 前端：`src/lib/requestDocument.ts` 的 `updateRequestName(source, name)`；错误类型 `RequestDocumentError` 携带 `line`/`column`。
- 夹具：`fixtures/yaml-roundtrip/request.yml` 与由 Document API 生成的 `request.edited.yml`。
- Rust 验证：直接解析夹具，并通过 `collection::load_collection` 加载包含编辑后请求的临时集合。

## 涉及的 Rust 与 TypeScript 概念

- TypeScript：`yaml` Document 节点修改、源 token 保留、错误位置解析、纯函数式编辑（抛错时不产生可写结果）。
- Rust：`serde_yaml_ng` 解析到 `serde_json::Value`、JSON Pointer 访问、字节级文件不变断言、测试夹具与临时目录。
