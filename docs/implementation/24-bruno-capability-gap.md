# 24 Bruno 能力对比与 P0/P1 实现范围

日期：2026-12-02

## 对比基准

Bruno 源码位于 `/Users/ssa-user/work/workspace/home-workspace/home-workspace/bruno`，浅克隆 HEAD 为 `1865ef9`。主要证据入口：

- `packages/bruno-app/src/components/Sidebar/NewRequest/index.js`
- `packages/bruno-app/src/components/Sidebar/Collections/Collection/CollectionItem/CollectionItemRow/index.jsx`
- `packages/bruno-app/src/components/Sidebar/Collections/Collection/CollectionRow/index.jsx`
- `packages/bruno-app/src/components/Sidebar/Collections/Collection/CollectionItem/RunCollectionItem/`
- `packages/bruno-app/src/utils/curl/parse-curl.js`
- `packages/bruno-app/src/utils/importers/`、`src/utils/exporters/`
- `packages/bruno-electron/src/ipc/collection.js`

## Trove 已有能力

Trove 当前已经具备 Bruno P0 主链的大部分能力：请求表单保存和 dirty 状态、请求/集合/文件夹配置编辑、环境 CRUD、请求页签恢复、右键菜单、新建/克隆/重命名/废纸篓删除、单请求执行、文件夹批量执行、cURL 粘贴创建、YAML 保真保存和路径安全校验。

## 差距分级

### P0（本轮全部补齐）

1. cURL 导入只覆盖基础 Header/Body；缺少 `--json`、`--data-urlencode`、`--form/-F`、`--cookie/-b`、`--user/-u`、`--head/-I`、digest/NTLM 等常用语义。
2. 新建请求入口没有 Bruno 式“HTTP/GraphQL/gRPC/WebSocket/From cURL”明确选择；当前仅能在已有请求 URL 输入框粘贴 cURL。
3. 集合树没有 Bruno 式 Copy/Paste；当前只有 Clone，不能把请求或文件夹复制到目标文件夹。
4. 集合根菜单没有 Run 入口，虽然文件夹批量执行底层已有。

### P1（本轮补齐可复用的桌面工作流）

1. 文件夹/集合 Runner 缺少配置确认：请求选择、递归、延迟和结果汇总入口。
2. 请求菜单缺少 Generate Code 入口；至少需要可复制的 cURL/HTTP 代码预览。
3. 缺少基础 Postman collection 导入/导出；本轮先落地 v2.x JSON 的 HTTP 请求、文件夹、headers、query、raw body 和 bearer/basic auth，未知字段保留诊断。
4. 缺少导入/导出后的本地集合创建桥接；导入必须在用户确认后写入新目录，不覆盖已有集合。

### P2/P3（保留为后续）

GraphQL/gRPC/WebSocket 执行器、API Specs/OpenAPI 同步、Mock Server、Examples、完整环境继承/.env、Git 操作、全量多格式转换、完整 Generate Code 语言矩阵和 Assert/Tests 汇总。这些需要新的执行器、转换器或数据模型，不能用现有 HTTP/YAML 桥接安全模拟。

## 实现约束

- 继续使用现有 OpenCollection YAML 和原子保存，不重写用户已有文件。
- 新建集合按 Bruno 语义处理目标目录：已存在且为空（忽略 `.DS_Store`）时复用；非空时创建 `名称 1`、`名称 2` 等唯一后缀目录，绝不覆盖已有文件。导入仍只写新目录，已存在目标失败并提示。
- cURL 解析保持纯函数，不执行 shell、不读本地文件、不联网。
- P0/P1 每项都要有纯逻辑或 Rust mutation 测试；完整 Tauri 构建后重启 `Trove.app`，真实窗口点击链路由人工确认。

## 本轮已落地

- cURL 解析扩展到 JSON、form-urlencoded、multipart、Cookie、Basic、HEAD、URL query、digest/NTLM warning 和 User-Agent。
- 新建请求弹窗增加独立文件名和可选 cURL 输入；树菜单增加 Copy/Paste、集合 Run 和 Generate Code（cURL/Raw HTTP）。
- Runner 增加递归开关、请求间隔和待运行数量预览。
- 新增 Postman v2 JSON 的导入/导出转换器与安全集合目录桥接；导入只创建新目录，导出只在用户选择目标文件后写入。

## 响应、编辑和调试体验增量

- 响应区增加拖动分隔条、折叠、左右布局、查找高亮、行号、JSON 树、JSONPath 基础过滤、下载、清空和字段路径复制。
- JSON 显示和 Body 格式化保留超长整数文本，避免接口 ID 因 JavaScript 数字精度丢失。
- Body 的 Multipart Form 改为可视化表格，支持 Text/File 类型、文件选择、多文件值和启用状态；Path 参数可以独立编辑并参与实际 URL 解析。
- `⌘/Ctrl+F` 会在响应正文或当前文本编辑器中搜索，当前编辑器匹配项会选中并显示计数。
- 执行事件携带脱敏后的解析请求链，Timeline 展示实际 Method、URL、Query、请求 Header、请求 Body、响应状态和耗时；自动登录脚本触发的子请求也会进入同一条链。
- 当前执行历史会保留本次会话的响应快照，点击 History 行可以重新查看响应、Timeline 和日志；应用重启后的历史仍然只保存摘要，这是后续持久化历史响应的工作项。
- 历史快照现在以脱敏 JSON 写入应用数据目录，重新打开工作区后仍可读取响应、Timeline、日志和断言结果。
- 请求页签支持拖动排序，集合树支持把请求或文件夹拖入同集合的目标文件夹；侧栏宽度、深色主题和快捷键配置均已持久化。
- Body、Script、YAML 统一使用带行号和基础语法高亮的代码编辑器，支持变量补全、自动缩进和查找替换。
- Assert 页按行保存断言，Tests 页在响应完成后展示结果；Runner 显示每条请求的完成状态、耗时和错误。
- Cookies 页展示 Cookie 管理入口并允许编辑显式 Cookie Header；底层 Cookie Jar 仍按集合和环境隔离。

OpenAPI/Swagger、Insomnia、WSDL、ZIP 批量导入、GraphQL/gRPC/WebSocket、API Specs、Mock Server、Examples、完整环境继承和 Assert/Tests 汇总仍按 P2/P3 保留。
