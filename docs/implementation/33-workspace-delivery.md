# Workspace 改造交付记录

日期：2026-12-08

## 交付内容

- Workspace 根 `workspace.yml`、旧目录 materialization、Workspace 生命周期和最近列表。
- Collection 成员添加、移除、重排与外部路径链接。
- Workspace 级共享环境、旧环境迁移、冲突保留、秘密源脱敏和私有值迁移。
- Postman Native Git v3 manifest 顺序读取、全量/多选导入、源目录只读和批量回滚。

## 自动化验收

- `pnpm typecheck`：通过。
- `pnpm test -- --run`：14 个测试文件、76 项测试通过。
- `pnpm build`：通过。
- `cargo test --manifest-path src-tauri/Cargo.toml`：全量通过（33 个库测试及全部集成套件）。
- `cargo fmt --manifest-path src-tauri/Cargo.toml -- --check`：通过。
- `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`：通过。
- `pnpm tauri build --bundles app`：通过，产物为 `src-tauri/target/release/bundle/macos/Trove.app`，版本 `0.1.1`，约 9.93 MiB。

## 人工验收边界

最终包已启动尝试检查，但本机处于 macOS 锁屏状态，系统自动化报告无法解锁；因此真实窗口内的 Workspace 下拉、空 Workspace、成员添加/移除/排序、共享环境和 Postman 全量/多选导入点击链路未由自动化代替确认。解锁后应按上述场景人工复核。
