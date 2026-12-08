# Workspace 级共享环境与迁移冲突

日期：2026-12-08

## 可见行为

- Workspace 根目录的 `environments/` 是所有 Collection 共用的命名环境目录。
- 打开旧目录时，Collection 级环境会非破坏性迁移到 Workspace 层；同名同内容只保留一份。
- 同名不同内容不会覆盖，冲突内容使用来源前缀保留，并在 WorkspaceView/UI 中显示冲突提示。
- 当前环境选择属于 Workspace，而不是每个 Collection；切换 Collection 时仍使用同一个环境选择。
- 环境创建、编辑、重命名、删除和秘密值保存都作用于 Workspace 级环境；秘密值继续进入应用的私有 Keychain 存储。
- 执行、变量预览和脚本上下文从 Workspace 级环境读取，旧的按 Collection 最近环境状态仍可读取并转换为当前 Workspace 环境。

## 验证

- Rust Workspace seam 测试覆盖旧环境迁移、同名同内容合并、同名不同内容冲突保留、共享环境加载和成员集合回归。
- 前端 typecheck、Vitest、Vite build 与 Rust 全量测试、fmt、clippy 作为交付门槛。
- Postman Workspace 环境导入在后续 #7 接入，本阶段不读取 Postman manifest。
