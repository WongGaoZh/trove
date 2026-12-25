# 子系统索引

改一个有设计文档的子系统之前，先读它的设计参考，再读源码入口。变更结束后：行为变了，更新对应的实现文档；规则变了，更新[首版设计](../specification.md)或本页的审查要点。

| 子系统 | 源码入口 | 设计参考 | 改动时重点看 |
| --- | --- | --- | --- |
| 集合加载与保存 | `src-tauri/src/collection/`、`src-tauri/src/watcher.rs` | [01 集合加载](../implementation/01-collection-loading.md)、[19 工作区导入](../implementation/19-workspace-import.md)、[34 集合文件监听](../implementation/34-file-watching.md)、[ADR 0001](../adr/0001-opencollection-storage.md) | 单文件失败不终止、原子保存、YAML 保真、工作区发现规则、防抖监听与不覆盖未保存修改 |
| 变量、草稿与 JSONC | `src-tauri/src/draft.rs` | [03 变量与草稿](../implementation/03-variables-draft-jsonc.md)、[12–17 日常功能](../implementation/12-17-daily-features.md) | 变量优先级、草稿版本、保存冲突 |
| 执行链与子请求 | `src-tauri/src/execution.rs` | [05 HTTP 执行器](../implementation/05-http-executor.md)、[07 自动登录](../implementation/07-run-request-autologin.md) | 自动登录、子请求调用链、脚本失败语义 |
| HTTP / Cookie / 代理 | `src-tauri/src/http.rs` | [05 HTTP 执行器](../implementation/05-http-executor.md)、[12–17 日常功能](../implementation/12-17-daily-features.md) | 超时、重定向安全、跨源剥离认证、代理与 TLS、正文上限 |
| QuickJS 脚本 | `src-tauri/src/script.rs` | [06 脚本运行时](../implementation/06-script-runtime.md)、[07 自动登录](../implementation/07-run-request-autologin.md) | `bru`/`req`/`res` 兼容、取消中断、变量提交 |
| 调度、取消与日志 | `src-tauri/src/execution_service.rs`、`src-tauri/src/scheduler.rs` | [08 取消与排队](../implementation/08-cancel-queue-logs.md) | 同 key 串行、全局并发、取消竞态、日志限额与遮蔽 |
| 私有值与 Keychain | `src-tauri/src/private.rs` | [12–17 日常功能](../implementation/12-17-daily-features.md) | `secret` 只进 Keychain、非秘密私有值落盘、日志遮蔽 |
| Tauri 桥 | `src-tauri/src/bridge.rs`、`src-tauri/src/lib.rs` | [首版设计：实施顺序与验证](../specification.md#实施顺序与验证)、[19 工作区导入](../implementation/19-workspace-import.md) | 命令契约、`spawn_blocking`、事件顺序、按集合定位 |
| MCP | `src-tauri/src/mcp.rs`、`src-tauri/src/mcp_settings.rs`、`src-tauri/src/bin/trove-mcp.rs`、`src/App.vue`（设置弹窗） | [MCP 设计](../design-mcp.md) | Workspace 别名边界、客户端配置原子写入、安装/卸载路径、工具契约 |
| 桌面界面 | `src/App.vue`、`src/lib/` | [首版设计：实施顺序与验证](../specification.md#实施顺序与验证)、[12–17 日常功能](../implementation/12-17-daily-features.md)、[20 Bruno 布局](../implementation/20-bruno-layout.md)、[21 右键菜单](../implementation/21-context-menu.md)、[22 请求表单保存](../implementation/22-request-form-save.md)、[23 配置编辑器与环境管理](../implementation/23-config-editors.md)、[24 Bruno 能力对比](../implementation/24-bruno-capability-gap.md) | 集合树折叠、环境按集合记忆、请求页签状态隔离、发送/取消闭环、遮蔽展示、布局层级、上下文菜单、表单保存与脏状态、配置编辑器、页签恢复、Bruno P0/P1 对比能力 |
| 构建与发布 | `src-tauri/tauri.conf.json`、`package.json` | [18 release 记录](../implementation/18-release-measurement.md)、[代码规范：发布](../code-standards.md#发布) | 版本三处一致、产物路径、验收命令 |

## 什么时候拆页

一个子系统的规则多到这张表放不下时，新建 `<subsystem>.md`，把设计参考、源码入口、审查要点和已知边界搬过去，并在上表留一行指针。拆页之前，这张表就是索引；它不从设计文档复制内容。

## 改完之后

- 行为变化：更新对应的 `docs/implementation/*.md`，写清新的可观察结果和验证方式。
- 规则变化：更新[首版设计](../specification.md)、[ADR](../adr/) 或[代码规范](../code-standards.md)，只在事实来源处改一次。
- 出现了新的坑：写进[错题本](../../LESSONS.md)，带证据。
