# P0 成熟度基线

日期：2026-12-23

## 认证闭环

- Basic、Bearer、API Key（Header / Query）在请求解析阶段生成实际请求配置。
- 请求 Auth 表单已提供 Basic、Bearer、API Key 和 OAuth2 Token Reference 的可视化编辑；Digest / NTLM 仍显示为明确不支持的协议，不会伪装成可执行。
- OAuth2 支持使用环境变量中的缓存 `access_token` / `id_token`，按 `tokenConfig.placement` 放入 Header 或 Query；自动取 token、刷新 token 和浏览器授权流程仍需独立实现。
- `config.clientCertificates` 支持按请求目标域名选择 PEM 证书 + 私钥或 PKCS#12 identity，并在 HTTP 客户端建立时加载。
- Digest、NTLM 等需要握手状态机的认证当前保持“明确阻塞并提示不支持”，不会静默发送错误凭证。
- API Key / OAuth2 的 literal token、用户自定义 Header 名和 Query 名会进入同一条 Timeline、响应、日志和历史脱敏链路。

## Workspace 外部同步

- 文件监听同时覆盖 Workspace 根目录、`workspace.yml` 和根 `environments/*.yml`。
- Workspace manifest 或环境文件发生外部变化时发送 `workspace-changed`，前端在没有未保存编辑、运行请求或保存任务时重新加载 Workspace。
- 集合文件变化继续发送 `collection-changed`，刷新只读集合与干净请求页签；脏页签、执行中页签和冲突页签不被覆盖。
- 监听变更采用 300ms 静默窗口合并事件；单个坏集合仍保留失败信息，不阻断其他集合。

## 回归体系

前端脚本分为两层：

```sh
pnpm typecheck
pnpm test:unit
pnpm e2e
```

- Vitest 只执行 `src/**/*.test.ts`，不会把 Playwright spec 误当成单元测试。
- Playwright 使用独立 `playwright.config.ts`，启动 Vite 本地服务，验证空 Workspace 的窗口壳、集合入口和搜索入口。
- macOS 本机使用已安装的 Chrome；其他环境执行 `pnpm exec playwright install chromium` 后再运行 E2E。
- 当前 E2E 是浏览器壳层回归，不替代真实 Tauri 窗口内的文件监听、Keychain 或系统对话框人工验收。

一键本地检查：

```sh
pnpm check
```

## 大组件拆分

Workspace 左侧集合树和环境区已抽为 `src/components/WorkspaceSidebar.vue`。它只通过 props / emits 接收视图数据和用户动作，不直接调用 Tauri 或读写集合文件；App 继续负责状态、命令和脏状态策略。后续可沿同一 seam 拆出 RequestEditor、ResponsePane 和 Runner，而不再把业务状态继续堆入 `App.vue`。

## 验证

- `pnpm typecheck`：通过。
- `pnpm test:unit`：19 个测试文件、92 条通过。
- `pnpm e2e`：1 条 Playwright smoke test 通过。
- `cargo test --manifest-path src-tauri/Cargo.toml`：64 条库测试及全部集成测试通过。
- `cargo fmt --manifest-path src-tauri/Cargo.toml -- --check`、`cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`：通过。
