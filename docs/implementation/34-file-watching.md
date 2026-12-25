# 34 集合文件监听与自动刷新

日期：2026-12-21

## 背景

外部工具（Bruno、编辑器、git 等）在已打开的集合目录中新增、修改或删除文件夹与请求文件时，Trove 只在启动和手动“重新加载集合”时读取磁盘，集合树保持旧快照。用户报告 Bruno 中能看到新建的 `CDM` 文件夹，而 Trove 看不到。

## 可见结果

- 打开工作区后，后端为每个已加载集合根目录启动递归文件监听（`notify`，`EventKindMask::CORE`），忽略隐藏文件/目录与 `node_modules`。
- 变更按 300ms 静默窗口防抖；一次突发写入只发送一次 `collection-changed` 事件，负载为 `{ collection_roots: string[] }`，只包含实际变化的集合根。
- 同一监听也分类 Workspace 根目录下的 `workspace.yml` / `workspace.yaml` 与 `environments/*.yml` / `*.yaml`，以独立的 `workspace-changed` 事件通知前端；集合事件仍只报告实际变更的集合根，不把 Workspace 配置文件混进旧事件。
- 前端收到事件后调用 `reload_collection` 刷新对应集合，并用新视图替换 `workspace.collections` 中的对应项；集合树自动出现新增、删除或改名的文件夹与请求，无需手动重新加载或重启。
- Workspace 事件通过现有 `open_collection` 重新读取 manifest、成员和共享环境，更新 Workspace 名称/成员/环境，并重新建立监听。仍属于 Workspace 的干净请求页签保留并刷新；从 manifest 移除的成员及其干净页签从当前视图移除。
- 自动刷新不覆盖未保存修改：请求页签处于脏状态、正在执行或保存时跳过；集合或文件夹配置视图有未保存修改时保留当前编辑内容。干净的已打开请求页签会通过 `refresh_request` 更新为磁盘内容，并保留当前响应。
- Workspace 刷新遇到脏请求、正在执行/保存的请求，或正在编辑的集合、文件夹、环境时会暂缓；保存、关闭或结束执行使阻塞状态清除后再合并刷新。一次 Workspace 刷新会替代同一批次排队的集合刷新。
- 切换工作区时旧监听被停止并替换为新集合根的监听；监听启动失败不影响工作区打开。
- 监听集合成员与 Workspace 根目录；外部 Collection 路径也单独监听。Workspace 环境变更目前只识别 `environments/` 直接子级的 YAML 文件，不递归监听更深层文件。

## 明确未覆盖

- 监听启动失败只在进程 stderr 记录，不在界面提示。
- 本机无法对真实窗口自动截图；真实窗口内的自动刷新需人工确认。

## 验证

2026-12-23 Workspace 监听扩展：

- `cargo test --manifest-path src-tauri/Cargo.toml --lib watcher::tests -- --nocapture`：6 个 watcher 单测通过，覆盖 Workspace/集合事件分类及临时目录实监听。
- `cargo test --manifest-path src-tauri/Cargo.toml --lib workspace::tests::reopening_reflects_external_manifest_and_environment_changes`：通过。
- `pnpm typecheck` 与 `pnpm build`：通过；`pnpm test`：18 个测试文件、87 条通过。
- 全量 `cargo test --manifest-path src-tauri/Cargo.toml`：60/61 通过；唯一失败为现有 mTLS PKCS#12 测试 `http::tests::pkcs12_client_identity_is_accepted_by_the_native_tls_backend`（证书 builder error），不在本次改动范围。
- 全量 `cargo fmt --manifest-path src-tauri/Cargo.toml -- --check` 仍报告其他正在修改的 Rust 文件格式差异；本次修改的 `watcher.rs` 与 `workspace.rs` 已单独通过 `rustfmt --check`。
- 真实窗口自动刷新尚未做点击式验收。

- `cargo test --manifest-path src-tauri/Cargo.toml --lib watcher`：3 个 watcher 测试通过（隐藏路径过滤、变更路径到集合根映射、真实临时目录新增文件夹与请求文件后回调）；连续运行 5 次均通过。
- `pnpm typecheck`：通过。
- `pnpm test`：15 个测试文件、79 个测试通过，包含新增 `collectionTree` 3 个测试（嵌套请求/文件夹查找与集合视图替换）。
- `pnpm build`：通过。
- `cargo test --manifest-path src-tauri/Cargo.toml`：全量通过。
- `cargo fmt --manifest-path src-tauri/Cargo.toml -- --check`：通过。
- `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`：通过。
- `pnpm tauri build --bundles app`：通过，产物 `src-tauri/target/release/bundle/macos/Trove.app`（17.85 MiB）；已替换 `/Applications/Trove.app` 并重新启动。

## 人工验证

- 已在 2026-12-21 重新启动 `Trove.app`。待人工确认：打开 `~/work/workspace/porsche-work/bruno-porsche`，在外部创建 `porsche-portal/CDM/new-request.yml` 或新建文件夹后等待约 0.3 秒，确认集合树自动出现新节点且无需手动重新加载。
- 待人工确认：请求页签有未保存修改时从外部修改文件，编辑内容不被覆盖；手动重新加载后仍走原有冲突提示。
