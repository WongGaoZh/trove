# 阶段 19：集合工作区导入

时间：2026-11-29。

> 产品显示名随后改为 Trove（宝匣），新的构建产物为 `Trove.app`；文中较早的构建记录使用旧名。

## 目标

一次打开某个目录下的所有 OpenCollection 集合，而不要求用户逐个打开。

## 行为

- 目录自身含 `opencollection.yml` / `opencollection.yaml`：按单集合打开，原有行为不变。
- 目录是集合的上级目录（如 `~/Documents/bruno`）：按名称排序扫描一级子目录，载入其中所有含根文件的集合。
- 隐藏目录（`.` 开头）和普通文件被忽略；没有任何集合时返回明确错误。
- 单个集合加载失败不阻断其他集合；失败路径与原因随工作区一起返回并在界面显示。
- 左侧树在多个集合时按集合分组；环境选择按集合分别记忆。
- 集合分组与文件夹可点击折叠/展开，折叠状态按“集合根 + 节点路径”记录，重新打开工作区时重置；点击集合分组只折叠，不改变当前选中请求。
- 执行、调度器、私有存储按集合隔离，并发信号量在整个工作区共享。
- 成功打开后，将用户选择的目录路径和每个集合当前环境名写入应用数据目录；启动时恢复该目录与仍存在的环境。首次启动无记录时保持空状态，目录不可用时保持空状态并显示错误。
- 最近打开记录使用独立 JSON 文件，不写入集合；只保存环境名称，不保存环境变量值。

## 命令契约

`open_collection(path)` 返回 `{ collections, failures }`。其余命令新增 `collectionRoot` 参数，以集合根目录（规范化绝对路径）定位集合：

- `get_request` / `refresh_request` / `save_request`
- `save_environment`
- `send_request`
- `cancel_execution` 与 `get_history` 跨集合聚合

## 验证

- Rust：91 个测试通过，其中 `collection_loading` 19 个（新增 4 个发现规则测试），`bridge` 新增 1 个工作区装配测试（两个有效集合 + 一个损坏集合 → 载入 2 个、报告 1 个失败）。
- 额外用临时测试验证真实目录 `~/Documents/bruno` 能发现并加载 `Sample API Collection`（验证后删除临时测试）。
- `cargo clippy --all-targets -- -D warnings`：通过。
- 前端：`pnpm typecheck` 与 3 个 Vitest 测试通过。
- 最近打开状态：Rust 单元测试覆盖无记录、路径与环境名称往返、损坏 JSON 错误提示。
- `pnpm tauri build --bundles app`：通过，产物 `Rust API Client.app` 9.22 MiB，已启动并置于前台。
- 真实窗口内的点击流程仍需人工确认（本机无 UI 自动化权限）。
