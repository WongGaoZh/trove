# 22 请求表单保存闭环

日期：2026-12-02

## 背景

Bruno 的日常编辑方式是“在表单里改 URL / Params / Headers / Body / Script，然后 Cmd+S 写回文件”。Trove 之前只有 YAML 面板能保存，表单修改只参与本次 Send，刷新或重开请求就丢。本次把这条闭环补上，作为 P0 的第一批。

## 可见结果

- URL、Method、Params、Headers、Body、Pre/Post Script 修改后，可以用 URL 栏的保存按钮或 `⌘S` 写回请求文件。
- 有未保存修改的请求页签显示橙色圆点；关闭页签、打开其他工作区、重新加载请求时会先确认。
- 切到 YAML 页签时，如果表单有未保存修改，YAML 源码会先按表单内容生成预览；在 YAML 里手改后，保存使用 YAML 内容。两边都改过时，保存前询问用哪一边。
- Headers 和 Vars 页签把“请求文件里的条目”和“从 folder.yml 继承的条目”分开显示；继承条目只读，保存只写请求文件。
- 保存只更新表单拥有的字段，保留请求里原有注释、`description`、未知字段、`tests` 等脚本项，以及未修改字段的原始写法。

## 文件操作契约

`src/lib/requestDocument.ts` 的 `updateRequestDocument` 使用 YAML Document API：

- 只写 `http.method`、`http.url`、`http.headers`、`http.params`、`http.body` 和 `runtime.scripts` 中表单负责的部分。
- 值没有变化时不调用 `set`，所以只改 URL 不会重排 Header、Body 或脚本。
- `http.headers` / `http.params` 按索引更新已有节点，保留 `description`、`type` 等表单不展示的字段；条目为空时删除整个字段。
- `body: null` 表示请求体类型不受表单支持，保持原文不动。
- `beforeScript: null` / `afterScript: null` 表示该阶段没有在表单里编辑，保留全部原有脚本项；空字符串表示删除该阶段；非空字符串表示更新第一条并合并同阶段的多条脚本。
- 输出前重新解析一遍；解析失败不返回替换文本。

`Request` 增加 `own_headers` / `own_variables`，`RequestView` 暴露 `own_headers` / `own_variables`。请求表单只编辑自有 Header；`send_request` 用“文件夹继承 Header + 表单自有 Header”重建请求，集合级 Header 仍由 `RequestDraft::from_collection` 合并。这样保存不会把继承 Header 复制进请求文件。

## 明确未覆盖

- Auth、Vars、Settings、Docs 的结构化编辑见 [23 配置编辑器与环境管理](23-config-editors.md)。
- 环境编辑器、集合/文件夹配置编辑器、新建集合入口和页签恢复见 [23 配置编辑器与环境管理](23-config-editors.md)。
- 请求 YAML 与表单同时编辑且都未保存时，只能二选一保存；没有三方合并。
- 编辑器仍是 textarea，没有 CodeMirror、语法高亮或变量补全。

## 验证

- `pnpm test`：当时 37 个测试通过，其中 `requestDocument.test.ts` 12 个覆盖字段更新、未修改时原文不变、继承字段保留、tests 脚本保留、空字段删除和非法输入。后续配置编辑器变更后的全量结果见 [23](23-config-editors.md)。
- `pnpm typecheck`：通过。
- `pnpm build`：通过。
- `pnpm tauri build --bundles app`：当时通过，产物 `Trove.app`；后续变更重新构建，见 [23](23-config-editors.md)。
- `cargo test --manifest-path src-tauri/Cargo.toml`：当时 108 个测试通过；`collection_loading` 新增自有/继承 Header 断言，`bridge` 新增草稿 Header 合并单元测试。`cargo fmt -- --check` 与 `cargo clippy --all-targets -- -D warnings` 通过。
- 真实窗口内点击式验收仍需人工完成：打开请求，改 URL/Params/Headers/Body/Script，确认页签出现橙点，按 `⌘S` 或保存按钮写回文件；关闭有修改的页签应弹出确认；folder.yml 有 Header 时，Headers 页签应把它显示为只读的 Inherited Headers。当前环境没有可用的自动截图流程。
