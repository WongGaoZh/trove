# 阶段 18：release 构建与验证记录

时间：2026-11-29。

> 2026-11-29 稍后产品显示名改为 Trove（宝匣），新的产物为 `Trove.app`；本页保留当时的旧名记录。

## 构建与启动

```sh
cd /path/to/trove
CARGO_HTTP_MULTIPLEXING=false pnpm tauri build --bundles app
```

- 退出码 0。
- 产物：`src-tauri/target/release/bundle/macos/Rust API Client.app`，9.20 MiB。
- `open ".../Rust API Client.app"` 后进程可启动并保持运行。
- 空闲主进程 RSS：约 83,744 KiB（`ps -o rss`，不含系统 WebKit 子进程；未做进程树归因）。
- 示例服务 `pnpm demo:server` 启动正常，`/get` 与 `/login` 返回预期 JSON。

## 自动验证

- Rust：86 个测试通过。
- `cargo clippy --all-targets -- -D warnings`：通过。
- 前端：`pnpm typecheck`、3 个 Vitest 测试、`pnpm build`：通过。

## 未完成

- 冷启动耗时、进程树总内存、大响应场景与 Bruno 对照测量。
- 真实窗口内点击式 E2E：当前机器无法截图/进行 UI 自动化（`screencapture` 失败，System Events 超时），需人工按 README 打开示例集合并发送 `dealers/list` 验证自动登录链路。
- 代码审查的 P0/P1 阻塞项已修复并复审 PASS；剩余 P2/P3 见任务 15–17 注释。
