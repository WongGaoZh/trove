# Workspace Collection 成员生命周期

日期：2026-12-08

## 可见行为

- 当前 Workspace 可以添加已有的 OpenCollection Collection；Workspace 外部 Collection 以绝对路径链接，不复制、不移动源目录。
- 可以从 Workspace 移除当前 Collection 成员；该动作只更新 `workspace.yml`，不删除 Collection 文件。
- 可以调整当前成员的前后顺序；重新打开 Workspace 后 manifest 顺序保持不变。
- 添加、移除和重排后，界面重新加载当前 Workspace，左侧树与 Collection 切换器使用 manifest 的成员顺序。
- 重复成员、无效 Collection 根文件和不完整的重排请求返回明确错误。
- manifest 在成员写回前做内容 hash 冲突检查；外部修改时拒绝覆盖。

## 验证

- Rust Workspace seam 测试覆盖外部成员登记、移除保留文件、成员顺序往返。
- 前端 typecheck、Vitest 和 Vite build 作为 UI 接入门槛；真实窗口点击式验收在最终交付阶段执行。
