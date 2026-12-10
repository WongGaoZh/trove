# Workspace manifest 与旧目录兼容打开

日期：2026-12-08

## 可见行为

- Workspace 根目录使用 `workspace.yml` 保存名称、类型和 Collection 成员。
- 打开没有 manifest 的目录时直接生成 manifest：目录自身是 Collection 时登记为 `.`，否则登记一级子目录中的 Collection；没有成员时生成空 Workspace。
- 已有 manifest 损坏时不回退到目录扫描；缺失、重复或无效成员只报告为失败，其他成员继续打开。
- Workspace 内成员保存相对路径，外部成员保存规范化绝对路径。
- 新建 Collection 时，如果目标目录已有 Workspace manifest，会同步把新成员追加到 manifest，保证重开 Workspace 不会丢失成员。
- Workspace 环境的作用域、一次性迁移边界和冲突处理以 [ADR 0003](../adr/0003-workspace-lifecycle.md) 为准。
- Collection loader 跳过 Workspace manifest 文件，避免单 Collection 旧目录升级后把 `workspace.yml` 显示成请求。
- Workspace 打开和 Collection 加载通过 `spawn_blocking` 执行，避免在 Tokio 运行时线程上进行目录扫描和文件写入。

## 验证

- Workspace seam 测试覆盖空目录、单 Collection 根目录、多 Collection 目录、相对/外部成员、坏 manifest、局部失败和成员注册后重新打开。
- bridge 测试覆盖 manifest 失败与 Collection 加载失败的合并返回。
- `pnpm typecheck`、`pnpm test`、`cargo test --manifest-path src-tauri/Cargo.toml`、`cargo fmt --manifest-path src-tauri/Cargo.toml -- --check`、`cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings` 通过。
- 真实窗口点击式验证仍需人工执行；本机不能用自动截图替代该验收。
