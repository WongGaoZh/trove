# Trove 架构问题与重构路线

评审基线为 `8fcc609`（0.1.1）。下文风险表描述评审时的状态。实施进度由 [#13](https://github.com/WongGaoZh/trove/issues/13) 跟踪。

优先保护用户集合和凭证，再让 Rust 核心脱离桌面运行时。保留 [OpenCollection 存储决策](adr/0001-opencollection-storage.md)，继续直接读写用户目录，保留 Git 工作流、未知字段、注释和原始格式。

## 实施进度与验证入口

- R1 由 [save.rs](../src-tauri/src/collection/save.rs) 负责同一份字节的内容与哈希、进程内写入互斥和仅新建写入。[保存测试](../src-tauri/tests/save.rs) 覆盖并发与外部改动。外部进程仍可能在最后一次校验与替换之间写入。
- R2、R4 使用原生 macOS Keychain 和工作区内的环境 ID；私有文件按路径串行化，删除/重命名支持回滚，旧集合迁移成功后清理旧账户。[私有存储测试](../src-tauri/tests/private_store.rs) 使用模拟后端。macOS 仍需验证授权提示、拒绝访问及旧凭证迁移。
- R3、R5、R6 的验证入口分别为 [执行链](../src-tauri/tests/execution.rs)、[排队与取消](../src-tauri/tests/scheduler.rs)、[日志](../src-tauri/tests/logs.rs)。执行结果在离开执行链前脱敏。历史摘要和日志独立淘汰，缺少日志链时只保留摘要。
- [trove-core](../src-tauri/core/Cargo.toml) 独立编译集合、变量、执行链、存储和 MCP 服务。模块源码沿用原路径。桌面包重新导出核心 API，保留 Tauri 命令、MCP 客户端配置和集成测试。Linux 与 macOS 验收命令见[代码规范](code-standards.md#验收)。
- 界面已抽出 [请求正文](../src/components/RequestBodyEditor.vue) 和 [响应预览](../src/components/ResponsePreview.vue)。页签状态仍由 App 管理。[浏览器回归](../e2e/workbench.spec.ts) 使用模拟桥接。MCP 设置命令已独立，其他命令分组和剩余编辑器拆分继续跟踪。
- [请求客户端](../src/lib/requestCommands.ts) 使用 [Rust 契约](../src-tauri/src/contract.rs) 生成的请求草稿、保存和发送结果、执行事件及错误码。修改契约后运行以下命令并提交生成文件。常规 Rust 测试只比较文件。环境命令和其他视图暂未迁移。

```sh
TROVE_UPDATE_BINDINGS=1 cargo test --manifest-path src-tauri/Cargo.toml --no-default-features --lib frontend_contract_matches_rust
pnpm typecheck
```

## 第一阶段　数据安全与运行稳定性

P0 优先处理可能覆盖文件或暴露凭证的问题。P1 处理凭证残留、取消延迟和长期运行的资源占用。建议从 R1 开始，用临时目录模拟外部编辑。

| 编号 | 现状与风险 | 建议改法与验收场景 |
|---|---|---|
| R1 · P0 | [集合](../src-tauri/src/bridge.rs)和[文件夹](../src-tauri/src/bridge.rs)分别读取正文与哈希。两次读取之间发生外部修改时，旧正文可能配上新哈希。[新建配置](../src-tauri/src/collection/mutate.rs)也可能覆盖打开后才出现的文件。 | 从同一份字节生成正文与哈希，区分“预期不存在”和“按版本更新”。串行处理应用内同路径写入，保留原子替换。模拟外部改写、新建和两个页签并发保存，冲突时磁盘内容与用户草稿均保留。 |
| R2 · P0 | [KeychainBackend](../src-tauri/src/private.rs) 将秘密作为 security 命令参数传递。读取时所有非零退出码都被当作未找到。 | 沿用 SecretBackend，macOS 改用原生 Keychain API。凭证不进入进程参数、错误或普通文件。用内存后端区分未找到、拒绝访问和写入失败。 |
| R3 · P0 | [调度器](../src-tauri/src/scheduler.rs)先保存脚本日志，[桥接层](../src-tauri/src/bridge.rs)随后才为前端事件脱敏。内存历史可能保留原文。 | 在日志进入存储和事件分发前统一脱敏。用虚构秘密覆盖正常返回、脚本异常、子请求与执行中更新的变量，检查内存记录、错误和界面事件。 |
| R4 · P1 | [重命名](../src-tauri/src/private.rs)复制私有值后保留旧条目，[删除环境](../src-tauri/src/bridge.rs)未同步清理私有存储。同名重建可能继承旧值。 | 已在应用私有目录维护稳定环境 ID；迁移成功后清理旧映射，保存/删除/重命名失败可恢复。验证改名后仍可使用、删除后同名重建不继承、不同工作区互相隔离。 |
| R5 · P1 | [同键排队](../src-tauri/src/scheduler.rs)等到自己的票号才检查取消。前序请求无限等待时，已取消任务可能持续占用队列。 | 等待期间响应取消并跳过已取消票号。阻塞 A、取消 B，在 A 结束前确认 B 返回且释放队列容量，随后 C 能按序执行。B 不发请求、不提交变量。 |
| R6 · P1 | [LogStore](../src-tauri/src/logs.rs)限制总字节和历史条数，但零字节日志链不会触发按字节淘汰。 | 对日志链数量和字节同时设限。连续记录大量空日志及大日志，验证两项上限与历史查询行为，明确已淘汰记录的显示方式。 |

每项单独复现和提交。使用仓库夹具、本地服务与模拟凭证，遵循[代码规范](code-standards.md)。相关实现见[调度与日志](implementation/08-cancel-queue-logs.md)和[私有值与保存](implementation/12-17-daily-features.md)。

## 第二阶段　独立 Rust 核心与持续集成

基线 Rust 包直接依赖 Tauri，云端 Debian 无法编译 GTK 绑定。本次实现已建立 Cargo Workspace，并把无桌面运行时的业务模块放入 `trove-core`。`cargo test -p trove-core` 和 workspace 的 `--no-default-features` 测试在 Linux CI 中执行，桌面 feature 继续由 macOS job 验证。

1. 先迁移集合解析、YAML 保存、变量和草稿及其测试，保持原有夹具可用。随后迁移 HTTP、QuickJS、调度器和执行链。
2. 核心通过接口获取凭证、应用目录和事件接收器。Tauri 负责系统实现、窗口、命令注册及事件转发。未来 CLI 复用同一执行入口。
3. Ubuntu CI 跑前端检查、核心测试、格式检查和 Clippy。macOS 跑桌面集成与应用构建。Windows 支持立项后再增加对应任务。

**完成条件**　在未装 GTK/WebKit 的 Linux 环境中，目标命令 `cargo test -p trove-core` 实际执行并通过迁入的测试，核心依赖树不引入 Tauri。macOS 继续按[发布验收要求](code-standards.md#验收)验证桌面端。拆包后同步更新验收命令和产物路径。

## 第三阶段　拆分界面和桥接层

[App.vue](../src/App.vue) 在基线有 8,286 行，包含脚本、模板和样式。[bridge.rs](../src-tauri/src/bridge.rs) 有 2,963 行，负责命令、工作区状态、请求执行与视图转换。按用户操作逐步迁移，每次保留可运行的应用。

- 先抽出请求编辑器与响应面板，按页签管理草稿、版本、执行 ID 和响应。再拆集合树、环境编辑器和导入流程。组件局部状态留在组件内，跨组件共享状态再评估 Pinia。
- Rust 按工作区、集合、环境、执行划分命令模块。业务流程下沉到应用服务，桥接层只做参数转换、调度和事件映射。阻塞操作通过专用线程执行。

**完成条件**　切换集合及页签时草稿互不覆盖，保存后响应保留，延迟事件不会写入错误页签，取消和重新加载仍可用。对照[子系统索引](subsystems/README.md)记录自动化覆盖和手工验证结果。

## 第四阶段　统一前后端契约

从 [saveRequestTab](../src/App.vue) 开始，将分散的 invoke 调用收口到类型化客户端。评估用 specta 或 tauri-specta 从 Rust 生成命令和事件类型，先验证可选字段、命名和错误序列化，再推广到执行与环境命令。

**完成条件**　返回字段变化可被 CI 检出。错误包含稳定错误码、可展示信息、脱敏详情和重试提示。界面能区分保存冲突、取消、超时和凭证不可用，无需匹配错误文本。

## 第五阶段　产品能力候选

合并上游变更后，已有最近工作区的页签恢复、请求搜索、历史快照、批量执行与断言结果。后续需分别验证崩溃后的未保存草稿恢复、历史重发时重新解析凭证、跨集合定位和批量执行的失败定位。OpenAPI 同步、响应对比、通用 CLI、流式协议与插件按独立需求评审。

| 顺序 | 范围 | 验收重点 |
|---|---|---|
| P0 | 崩溃恢复、历史重发、全局搜索与快捷命令 | 恢复草稿前检查磁盘版本，重发时重新解析凭证，搜索结果能定位原集合。 |
| P1 | Collection Runner、断言、OpenAPI 导入同步、响应对比 | 桌面与 CLI 共用执行语义，批量运行能定位失败项，导入前可预览差异。 |
| P2 | CLI、WebSocket、SSE、gRPC | CLI 可在无窗口环境返回明确退出码，流式请求支持取消和资源释放。 |
| P3 | 插件机制 | 先明确扩展点、权限范围、版本兼容和故障隔离。 |

如历史和搜索需要持久化，可评估 SQLite 保存脱敏历史、索引和缓存。索引应能从集合重建，历史支持容量限制、过期和清除。凭证保存在系统凭证库，草稿恢复需单独设计敏感字段处理。以上候选方案均需按 issue 评估后实施。
