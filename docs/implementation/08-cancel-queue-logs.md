# 阶段 08：取消、排队、环境提交与日志边界

运行验证：

```sh
cd /path/to/trove
cargo test --manifest-path src-tauri/Cargo.toml --test scheduler --test logs
```

## 调用入口

- 桌面和 MCP 入口统一调用 `execution_service::PreparedExecution::new` / `ExecutionService::submit`；在提交时固定集合、环境、HTTP Client，实际执行继续由同一个调度器负责。入口分别选择 `SessionMode::Stateful`（桌面现有会话）与 `SessionMode::Stateless`（MCP 不新增秘密或会话访问），MCP 使用 `wait_until_done` 处理等待取消。参见 [MCP 设计](../design-mcp.md#2-桌面与-mcp-共用执行服务)。

- `scheduler::ExecutionScheduler::submit(key, request_id, variables)`：提交一次性执行。
- `submit_stateful` / `set_environment_state` / `environment_state`：按稳定 key 读取与提交环境会话变量。
- `ExecutionHandle::cancel()` / `status()` / `wait()`：取消、观察状态与获取结果。
- `logs::LogStore`：每条链与全局日志限额、最近 50 次执行元数据。

## 已实现的行为

- 同一 key 串行；不同 key 并行；全局活跃执行链上限 2；等待队列上限 100，队满返回 `QueueFull`。
- 子请求在所属链内执行，不进入顶层队列。
- 取消令牌同时驱动 QuickJS 中断与 HTTP `select!`；取消活动请求会停止脚本、子请求和网络。
- 排队请求取消后不会发出网络请求；活动请求取消后可观察 `Cancelling`，任务确认后变为 `Cancelled`。
- 取消后的脚本变量写入被拒绝；调度器只在未取消时把执行结果提交回环境状态；取消前已完成的远程响应保留在 `Cancelled { response: Some(..) }` 中。
- 每条链日志超过 1,000 条或 1 MiB 时淘汰旧条目并记录 `omitted`；全局日志超过 5 MiB 淘汰最旧链；历史保留最近 50 次。
- 测试覆盖串行/并行、活跃上限、队满、取消脚本、取消网络、取消子请求、排队取消、提交竞态与日志/历史限额。

## 当前边界

- 调度器以调用方提供的稳定 key 按提交 ticket FIFO 串行；环境的界面级重命名/删除闸门在 15 接入。
- 调度器在 Tokio 运行时内提交任务，实际请求通过 `spawn_blocking` 调用阻塞执行器；界面桥接必须遵守这一点。

## 涉及的 Rust 概念

- `tokio::sync::Semaphore` 控制全局并发，每个 key 用 ticket 队列和 `Notify` 保证提交顺序，`oneshot` 返回结果。
- `CancellationToken` 使用 `AtomicBool` 与 `Notify`，同时服务同步脚本中断和异步 HTTP 取消。
- `QueueSlot` 的 `Drop` 保证排队计数在所有退出路径正确回收。
- `spawn_blocking` 与 `tokio::select!` 组合，把阻塞执行器接入异步调度。
- `LogStore` 用 `VecDeque` 做有界淘汰，保持内存上限。
