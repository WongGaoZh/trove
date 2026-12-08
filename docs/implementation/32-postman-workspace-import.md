# Postman Native Git v3 Workspace 导入

日期：2026-12-08

## 可见行为

- 读取 Postman Workspace 根目录 `.postman/resources.yaml`，按 `localResources.collections` 顺序识别顶层 Collection；嵌套文件夹定义和空普通目录不会成为顶层成员。
- 没有 manifest 时保留 `collections` 目录降级扫描，并在导入确认中明确提示；没有任何候选时不会写回 Postman 源目录。
- 从 Workspace 菜单选择 Postman 目录时，可全选或多选 Collection；当前 Workspace 追加导入，未打开 Workspace 时创建新的 Trove Workspace。
- 导入前一次性读取和转换所有选中 Collection，预检目标名称/目录；目标 Workspace、Collection 目录和 manifest 注册由一个批量导入操作完成，失败会回滚本次创建内容。
- Postman `postman/environments` 随 Collection 转换后由 Workspace 环境迁移流程合并到目标 Workspace，沿用同名冲突保留策略。
- Postman 源目录只读；现有单 Collection Postman JSON/Git v3 导入入口继续兼容。

## 验证

- Rust Postman Native 测试覆盖 manifest 顶层顺序、嵌套定义过滤、空目录和降级扫描。
- 前端 Postman 转换/多选状态测试、typecheck、Vitest、Vite build 与 Rust 全量测试作为交付门槛。
- 真实窗口的全量/选择性导入仍需在最终 #8 人工验收。
