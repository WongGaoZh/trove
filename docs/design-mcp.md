# Trove MCP 设计

初稿日期为 2026-12-20。已实现工作区发现与授权，网络确认及 URL 策略仍为设计目标。

## 目标

为 Trove 提供一个可被 Claude、Codex 等 MCP 客户端调用的本地 API 工具。MCP 客户端可以发现工作区中的 Collection 和请求，读取脱敏后的请求信息，并在明确的本地策略范围内执行请求。执行结果沿用 Trove 已有的变量、脚本、认证、Cookie、超时、取消和日志语义。

当前版本目标是“可查询、可执行、可维护”。请求文件允许修改已有请求的 URL、Query、Header、Body 和请求级脚本，也支持创建、删除、重命名、移动、克隆请求及文件夹，以及创建 Collection、保存 Folder/Collection 配置和维护 Workspace 环境。导入导出和任意文件访问仍不属于当前版本。

## 关键决策

### 1. MCP 是独立的 headless 进程

MVP 提供 `trove-mcp` 可执行文件，通过 stdin/stdout 使用 MCP 的 JSON-RPC transport。它不启动 WebView，也不依赖 Tauri 窗口。MCP 进程从配置文件读取多个 Workspace 别名，调用时只能选择已配置的别名。

这样可以复用 Rust 执行内核，也能让桌面应用和 MCP 进程互不抢占窗口状态。MCP server 直接向主代理暴露结构化工具，主代理直接调用工具，不需要子代理作为中间层。后续若需要让 MCP 控制已打开的桌面窗口，再增加受限的本地 IPC 工具，不改变 headless 工具契约。

### 2. 先抽取核心服务，再接协议层

当前业务模块集中在 `src-tauri/src`，其中 `collection`、`execution`、`http`、`script`、`scheduler`、`variables` 和 `workspace` 是 MCP 所需的核心。建议拆出可被两个入口共享的 `trove-core` crate：

```text
crates/
  trove-core/       # Workspace、Collection、执行器、变量、脚本、日志、取消
  trove-mcp/        # MCP server、工具参数校验、结果映射、权限策略
src-tauri/          # Tauri bridge 和桌面状态，只调用 trove-core
```

第一步可以先在现有 crate 内建立 `core` 公共模块，确认测试通过后再物理拆 crate。不要从 `bridge.rs` 复制一套执行逻辑。

### 3. 传输只选 stdio

MVP 使用 stdio，避免监听端口、跨进程认证和局域网暴露。日志只能写 stderr，stdout 保留给 MCP JSON-RPC。HTTP 请求日志和脚本日志通过工具结果返回或写入受限的执行历史，不能混入协议流。

### 4. Headless 工具优先，桌面工具独立

`trove.list_*`、`trove.get_*`、`trove.run_request` 和 `trove.update_request` 直接在 MCP 进程中执行。它们不要求 Trove 桌面应用打开。未来的 `trove.open_request_in_app`、`trove.run_request_in_app` 等工具才需要桌面进程，并在工具描述中明确标注这一要求。

### 5. 桌面端只做安装与配置入口

设置页从最近记录发现候选工作区，优先展示当前项。发现不授予访问权。勾选并保存后，`shared` 存储稳定名称和规范化路径，默认只读，`edit` 和 `run` 分别控制修改与执行。高级 `workspaces` 别名继续拥有完整权限。权限按入口独立计算，重叠集合可能仍经另一入口可写。

## MCP 能力

### Resources

资源用于稳定、只读的上下文，内容默认脱敏。

| URI | 内容 |
| --- | --- |
| `trove://workspace` | 工作区名称、根路径、Collection 列表、加载诊断 |
| `trove://collection/{id}` | Collection 元数据、请求树、可执行性诊断 |
| `trove://request/{collection}/{path}` | 请求方法、URL 模板、参数、非秘密 Header、正文类型和脚本阶段摘要 |
| `trove://history/{execution_id}` | 已完成执行的状态、耗时、脱敏 Header、正文摘要和日志 |

资源不能返回 Keychain 值、环境私有值、完整 `Authorization`、Cookie 或未脱敏的脚本日志。

### Tools

当前提供 27 个工具。参数示例与验证范围见[发现与调试](implementation/36-mcp-debugging.md)。

| 工具 | 作用 | 副作用 |
| --- | --- | --- |
| `trove.list_workspaces` | 列出共享名及手动别名 | 无 |
| `trove.resolve_workspace` | 检查可用性和 read、edit、run 权限 | 无 |
| `trove.search_requests` | 跨集合检索、分页和字段筛选 | 无 |
| `trove.validate_collection` | 定位配置问题及阻塞的请求 | 无 |
| `trove.preview_request` | 脚本执行前解析请求草稿并脱敏 | 无 |
| `trove.get_effective_config` | 查看继承后的认证类型、Header 和脚本 | 无 |
| `trove.list_collections` | 列出 Collection 和加载诊断 | 无 |
| `trove.create_collection` | 在 Workspace 中创建 Collection | 写入 Workspace manifest 与目录 |
| `trove.list_requests` | 按 Collection 列出请求树 | 无 |
| `trove.get_request` | 读取一个请求的脱敏详情 | 无 |
| `trove.create_request` | 创建请求文件 | 写入请求文件 |
| `trove.update_request` | 修改并保存已有请求的 URL、Query、Header、Body 或请求级脚本 | 写入请求文件 |
| `trove.rename_request` | 重命名请求文件并更新 `info.name` | 写入请求文件 |
| `trove.move_request` | 将请求移动到 Collection 内其他文件夹 | 移动请求文件 |
| `trove.clone_request` | 克隆请求并更新 `info.name` | 写入新请求文件 |
| `trove.delete_request` | 删除请求（移到系统废纸篓） | 移动请求文件到废纸篓 |
| `trove.create_folder` | 创建文件夹 | 创建目录 |
| `trove.save_folder_config` | 保存 Folder 配置源码 | 写入 folder.yml/yaml |
| `trove.save_collection_source` | 保存 Collection 根文件源码 | 写入 opencollection.yml/yaml |
| `trove.list_environments` | 列出环境名称，不返回值 | 无 |
| `trove.create_environment` | 创建环境文件 | 写入 environments 目录 |
| `trove.delete_environment` | 删除环境（移到系统废纸篓） | 移动环境文件到废纸篓 |
| `trove.save_environment_source` | 保存环境 YAML 源码 | 写入环境文件 |
| `trove.run_request` | 绑定环境执行请求，支持已有 `bru.runRequest` 子请求链 | 发起网络请求，可能执行脚本 |
| `trove.get_request_history` | 查看当前 MCP 进程的执行摘要与快照 | 需要执行权限 |
| `trove.get_timeline` | 查看子请求、状态及耗时 | 需要执行权限 |
| `trove.compare_responses` | 对比同一集合的两个执行结果 | 需要执行权限 |

`run_request` 使用 `workspace`、`collection`、`request`、可选的 `environment` 和 `overrides`。临时参数只影响本次草稿，脚本仍可修改发送内容。主动取消和网络确认属于后续设计。

`update_request` 只接受已加载请求的结构化补丁，字段范围限定为 URL、Query、Header、Body 和请求级脚本。MVP 不要求保存前确认，也不接受任意文件路径或整段文件替换。

返回值采用稳定 JSON 结构：

```json
{
  "run_id": "…",
  "status": 200,
  "headers": [["content-type", "application/json"]],
  "body": "{}",
  "truncated": false,
  "duration_ms": 123,
  "logs": ["…"]
}
```

MVP 默认返回完整正文。仍然沿用核心的正文配额、超时、取消和日志上限，超过上限时返回明确错误，不能静默截断。

## 桌面端设置页

从 Workspace 下拉菜单的「设置…」进入 MCP，管理安装、客户端和工作区共享。

### 安装状态

- **命令路径**：展示当前 `trove-mcp` 的安装位置，默认 `~/.trove/bin/trove-mcp`，Windows 使用 `~/.trove/bin/trove-mcp.exe`。
- **安装来源**：从桌面可执行文件所在目录复制 `trove-mcp`，Windows 使用 `trove-mcp.exe`。macOS 复制后保留可执行权限。
- **版本**：展示构建版本和已安装及随应用提供的命令哈希，用于提示更新。不检查远程更新。
- **安装 / 卸载**：设置页直接执行安装和卸载逻辑，不依赖用户手工粘贴命令。
- **配置文件**：固定 `~/.config/trove-mcp/config.json`，与现有 Codex 配置一致；不存在时在保存别名时创建。

### MCP 客户端配置

检测本机已安装的客户端，只对检测到的客户端显示安装/移除操作；未检测到则显示「未检测到」。

| 客户端 | 检测与写入位置 | 写入方式 |
| --- | --- | --- |
| Codex | `~/.codex/config.toml` 的 `[mcp_servers.trove]` | 原子编辑 TOML，保留其他配置与注释 |
| Claude Code | `~/.claude.json` 的 `mcpServers.trove` | 原子编辑 JSON |
| Claude Desktop | macOS 使用 `~/Library/Application Support/Claude/claude_desktop_config.json`，Windows 使用 `%APPDATA%/Claude/claude_desktop_config.json` | 原子编辑 JSON |
| Cursor | `~/.cursor/mcp.json` | 原子编辑 JSON |

每个客户端条目指向已安装的命令路径和固定配置文件路径。写入前在设置页展示目标文件路径和将要添加的条目；只新增或更新 `trove` 条目，不覆盖其他 server。移除只删除 `trove` 条目。配置格式解析失败时拒绝写入并显示错误，不覆盖原文件。

### Workspace 别名

设置页同时管理 `~/.config/trove-mcp/config.json` 的 `workspaces` 映射：添加别名和目录、修改路径、删除别名。别名规则沿用现有校验（非空、不含路径分隔符、不是 `.` 或 `..`）。保存使用原子替换。

## 权限与安全边界

1. 启动参数中的 Workspace 根目录必须规范化，并限制所有路径解析在该根目录或已登记的外部 Collection 内。
2. 当前读取历史、时间线、对比响应和执行请求都要求 run 权限。后续计划让 `run_request` 要求 MCP 客户端传 `confirm_network: true`，并可通过本地配置设置为每次确认或仅允许离线/本地地址。
3. 建议加入 URL 策略：`deny_all`、`localhost_only`、`workspace_allowlist`、`any`，默认 `localhost_only` 或由用户首次启动时选择。策略在 Rust 边界检查最终解析 URL，不能只检查模板。
4. 环境秘密值继续由 Keychain/私有存储提供给核心执行器，但永远不作为 MCP 参数、资源或日志返回。响应中的已知秘密和脚本输出复用核心遮蔽逻辑；`Authorization`、Cookie、`Set-Cookie`、`Proxy-Authorization`、`X-OMP-Token` 和 `X-JWT-Token` 响应头始终遮蔽。
5. MCP 进程不提供任意文件写入、执行 shell、读取任意路径或安装依赖的工具。写入能力只限于已登记的 Workspace/Collection 内的请求、文件夹、Collection 根文件和环境文件，不支持导入导出或任意路径操作。
6. 每个执行沿用现有队列、并发上限、脚本预算、HTTP 超时、正文缓存、取消竞态和历史保留规则。MCP 只能缩小这些上限，不能放宽。

MCP 的请求列表和详情会遮蔽 URL 中的敏感查询参数、认证信息、敏感 Header、参数以及 JSON 和表单中的敏感字段。执行结果会合并环境秘密、dotenv、请求认证和显式敏感字段的已知值，并遮蔽响应、日志和错误中的这些值。自定义认证字段名也参与遮蔽。结构化 JSON 响应中的敏感字段会额外遮蔽。任意自由文本和脚本中未标识的未知秘密无法可靠识别，调用方应避免将凭证直接写入这些位置。

## 进程与生命周期

```mermaid
sequenceDiagram
  participant Host as MCP Host
  participant Server as trove-mcp
  participant Core as trove-core
  participant Net as HTTP/Script
  Host->>Server: initialize / tools.list
  Host->>Server: trove.run_request
  Server->>Core: 校验路径、环境和 URL 策略
  Core->>Net: 执行请求与脚本链
  Net-->>Core: 响应、日志、环境会话更新
  Core-->>Server: ExecutionResult
  Server-->>Host: 脱敏结构化结果
```

新版 stdio 服务每次调用加载一次配置，撤销从下次调用生效。切换窗口不会改变工作区绑定，已开始的请求不受撤销影响。配置失效时不使用旧授权。仅打开已有工作区清单，不创建清单或迁移环境。旧版命令需更新并重启一次。

## 错误契约

工具业务错误通过 `isError: true` 返回，文本和 structuredContent 都保留 error，并提供 code、message、retryable。后续目标包括稳定的 `code`、`message`、`path`、`field` 和 `retryable` 字段。至少包含 `workspace_not_found`、`collection_not_found`、`request_not_found`、`unsupported_request`、`environment_not_found`、`network_confirmation_required`、`url_policy_denied`、`execution_timeout`、`execution_cancelled` 和 `execution_failed`。message 面向用户，内部堆栈只进 stderr 或受控调试日志。

## 实施阶段

1. **核心边界**：给现有执行器定义不依赖 Tauri 的服务接口，补充脱敏视图和 URL 策略测试。
2. **协议骨架**：新增 `trove-mcp` 二进制，实现 initialize、resources/list、resources/read、tools/list 和只读工具。
3. **执行闭环**：接入 `run_request`、结果映射、取消、超时和执行历史，使用本地 demo 服务验收。
4. **客户端配置与文档**：提供 Claude/Codex 的本地配置示例，说明 Workspace 参数、网络策略、秘密值行为和排查方式。
5. **桌面端设置页**：在 Trove 桌面端增加「设置 → MCP」，实现安装状态、安装/卸载、四个客户端配置写入/移除和 Workspace 别名管理；不做访问策略。
6. **可选桌面联动**：在独立需求中评估 IPC，不把桌面窗口状态作为首版 MCP 的依赖。

## 验收重点

- MCP stdout 始终是合法 JSON-RPC，stderr 不影响协议。
- 无法访问 Workspace 根外文件，无法通过参数改变请求 URL 或脚本。
- 未确认网络或违反 URL 策略的请求不会发出网络连接。
- 自动登录、变量更新、HTTP 非 2xx、脚本失败、取消和超时与桌面执行结果一致。
- 响应、环境、日志和错误中没有已知秘密泄漏。

## 本地启动

配置文件使用 JSON，Workspace 只通过别名暴露：

```json
{
  "workspaces": {
    "demo": "/absolute/path/to/workspace",
    "porsche": "/absolute/path/to/porsche-workspace"
  }
}
```

启动 MCP server：

```sh
cargo run --manifest-path src-tauri/Cargo.toml --bin trove-mcp -- /absolute/path/to/trove-mcp.json
```

MCP 客户端的 server 配置指向上述可执行文件和配置文件。工具调用使用 Workspace 别名，不直接传本地目录。
- Rust 单元/集成测试覆盖工具参数边界、路径穿越、URL 策略、脱敏、协议错误和执行闭环；目标覆盖率保持项目 80% 以上。
