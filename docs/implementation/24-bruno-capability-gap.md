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

OpenAPI/Swagger、Insomnia、WSDL、ZIP 批量导入、GraphQL/gRPC/WebSocket、API Specs、Mock Server、Examples、完整环境继承和 Assert/Tests 汇总仍按 P2/P3 保留。
