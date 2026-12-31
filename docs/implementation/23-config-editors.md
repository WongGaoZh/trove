# 23 配置编辑器、环境管理与页签恢复

日期：2026-12-02

## 交付范围

- 请求 Auth / Vars / Settings / Docs 不再是只读展示，改为结构化编辑器并通过现有请求保存流程写回 YAML。
- 集合视图增加 Headers / Vars / Auth / Settings 配置页，保存到根文件 `request.*`。
- 文件夹右键菜单增加“文件夹设置”，可编辑文件夹级 Headers / Vars，保存到 `folder.yml`；没有文件时创建。
- ENVIRONMENTS 支持新建、编辑、重命名、删除环境，变量表格支持名称、类型、Secret、启用状态。
- 侧栏 **+** 按钮打开添加菜单：新建集合、打开工作区、导入 Postman JSON、导入 Postman Git v3；集合下拉菜单的“新建集合…”保留。
- 新建集合的默认上级目录是当前工作区根目录；当前工作区本身是单个集合时默认指向它的父目录，避免新集合落在不可见的子目录里。
- 新建集合弹窗分开填写集合名称和文件夹名称；文件夹名称留空时使用集合名称。目标目录已存在且为空（忽略 `.DS_Store`）时复用该目录，非空时按 Bruno 语义创建 `名称 1`、`名称 2` 等唯一后缀目录，不覆盖已有文件。
- 最近工作区保存打开的请求页签和激活页签，重启后恢复；请求不存在时跳过。

## 请求配置编辑器

`src/components/ConfigEditor.vue` 复用 Headers / Vars / Auth / Settings / Docs 五种表单：

- Auth 支持 none / inherit / basic / bearer / custom JSON；Basic 和 Bearer 使用字段，其他类型用 JSON 保底。
- Vars 支持 string / number / boolean、secret、disabled；Secret 值不写入请求或集合 YAML。
- Settings 支持 timeout、followRedirects、maxRedirects、forwardAuthorizationHeader，空值或 inherit 表示沿用上层。
- Docs 是 Markdown 文本编辑，保存到请求 YAML 的 `docs`。
- 继承 Header/Vars 在编辑区下方只读展示；保存只写当前文件。

`updateRequestConfig`（`src/lib/configDocument.ts`）通过 YAML Document API 更新 `http.auth`、`runtime.variables`、`settings`、`docs`；值未变化时不写入。

发送请求时，`send_request` 使用草稿中的 auth/settings/variables；变量按“文件夹继承 + 请求自有”合并，集合级变量仍由 `VariableContext` 合并。

## 集合与文件夹配置

- 集合配置来自根文件 `request.headers/variables/auth/settings`；保存时和集合脚本一起走 `save_collection_source`，成功后重新加载集合快照。`HttpOptions` 读取集合 Settings 时同时兼容 `request.settings` 直接键和旧夹具的 `http.*` 嵌套。
- 文件夹配置来自 `folder.yml` 的 `request.*`。`get_folder_config` 返回 source/hash/字段；`save_folder_config` 在文件不存在时创建，存在时按 hash 原子替换。
- 文件夹级 Auth / Settings / Scripts 目前在加载阶段会阻止该文件夹请求，因此界面只开放 Header / Vars 编辑，保存时保留原有 Auth/Settings/Scripts 不变。

## 环境管理

- `EnvironmentView` 增加 `source`、`hash`、`variables`；Secret 变量的值不返回前端。
- 新建环境调用 `create_environment`，生成 `environments/<name>.yml`。
- 编辑环境用变量表格生成 YAML，调用 `save_environment_source`；Secret 输入写入 `save_environment_private`（macOS Keychain），YAML 不写 Secret 值。
- 重命名调用 `rename_environment`，同时更新文件内的 `name`；删除把环境文件移到废纸篓。
- 内联在集合根文件里的环境只读，提示不能在应用内编辑。

## 新建集合与页签恢复

- `create_collection(parent, name, folderName)` 在上级目录创建或复用集合目录并写入根文件；`name` 写入 `info.name`，`folderName` 仅决定路径。前端随后重新打开该上级目录，保留工作区内其他集合。
- 新建集合的上级目录选择默认指向当前工作区根目录；当前工作区本身是单个集合时默认指向它的父目录，避免新集合落在不可见的子目录里。
- `recent-workspace.json` 增加 `tabs`（`collection_root` + `request_id`）和 `active_tab`，旧文件缺少字段时按空列表读取。
- 打开/关闭/切换页签后 250ms 防抖保存；恢复工作区时按保存顺序重新请求并打开页签，再激活保存的索引。

## 明确未覆盖

- 文件夹级 Auth / Settings / Scripts 的执行支持仍未实现；编辑器不开放这些页签。
- 请求/集合/文件夹级 Secret 变量只保留 YAML 原有值，不写入新输入的秘密值；环境 Secret 的新值写 Keychain，环境文件里已经存在的 Secret `value` 原文会保留。
- 请求和集合配置编辑器仍是 table/textarea，没有 CodeMirror、语法高亮或变量补全。
- 真实窗口点击式验收需要人工完成；本机没有可用的自动截图流程。

## 验证

- `pnpm typecheck`：通过。
- `pnpm test`：43 个测试通过，新增 `configDocument.test.ts` 覆盖请求/集合/环境配置更新、清除字段、Secret 值保留和非法 JSON；`contextMenu.test.ts` 覆盖文件夹设置菜单项。
- `pnpm build`：通过。
- `cargo test --manifest-path src-tauri/Cargo.toml`：112 个测试通过；新增环境/文件夹配置/新建集合的 mutation 测试，最近工作区测试覆盖 tabs/active_tab，HTTP 设置测试覆盖集合 `request.settings` 直接键。
- `cargo fmt -- --check`、`cargo clippy --all-targets -- -D warnings`：通过。
- `pnpm tauri build --bundles app`：通过，产物 `Trove.app` 9.49 MiB；退出旧实例后重新启动，`lsappinfo front` 确认 Trove 在前台。真实窗口点击链路仍待人工确认。

### Overview 标签

- 首次打开工作区或上次已关闭所有标签时展示欢迎页。点击侧栏集合名称打开 Overview，切换请求时保留该集合入口。
- 点击 × 或在当前 Overview 按 ⌘W 关闭，未保存的配置需确认丢弃。关闭最后一个请求时仅返回仍打开的 Overview。
- 按工作区在本机记录 Overview 对应集合及是否激活，重启时仅恢复仍存在的集合。回归测试见 e2e/workbench.spec.ts。
