# Workspace 生命周期与最近列表

日期：2026-12-08

## 可见行为

- Workspace 下拉菜单提供创建、打开、导入、重命名和管理入口，并显示当前 Workspace 名称与根路径；Postman Workspace 导入见[阶段 32](32-postman-workspace-import.md)。
- 新建 Workspace 会创建根目录、`workspace.yml` 和空的 `collections/` 目录，不自动生成 Collection。
- Workspace 重命名只更新 manifest 的 `info.name`，根路径和成员文件不变。
- 最近状态从旧的单 Workspace JSON 兼容升级为 Workspace 列表，按最近打开顺序保存路径、名称、页签和应用私有状态。
- 管理列表显示每个最近 Workspace 是否仍存在；“移除最近”只更新应用私有列表，不删除 Workspace、Collection、环境或请求文件。
- 启动时恢复 active Workspace；切换 Workspace 使用其保存的环境选择和请求页签状态。

## 验证

- Rust 测试覆盖旧单 Workspace JSON、多个 Workspace 顺序、移除最近不碰磁盘、新建空 Workspace、重命名和失效路径视图。
- 前端 `workspaceState` 测试覆盖路径规范化、最近项置顶去重、移除和显示名称回退。
- `pnpm typecheck`、Vitest、Rust 全量测试、fmt 和 clippy 通过。
- 真实窗口点击式验收仍需在最终交付阶段人工执行。
