# Bruno Workspace 持久化调研

调研对象：本地 Bruno 源码 checkout（`bruno`，当前 checkout `1865ef9`）。以下结论均来自 Bruno 的 Workspace 配置、IPC、Store 和测试代码。

## 结论

### 1. Workspace 是有自己文件的独立容器

Bruno 在 Workspace 根目录写入 `workspace.yml`，并要求打开 Workspace 时该文件存在；配置必须声明 `info.type: workspace` 和 `info.name`。

- `packages/bruno-electron/src/utils/workspace-config.js:182-215`：校验 Workspace 路径、创建默认配置。
- `packages/bruno-electron/src/utils/workspace-config.js:234-249`：读取根目录下的 `workspace.yml`。
- `packages/bruno-electron/src/utils/workspace-config.js:311-327`：校验 `info.type` 和名称。

最小结构由 Bruno 生成：

```yaml
opencollection: 1.0.0
info:
  name: My Workspace
  type: workspace
collections: []
specs: []
docs: ''
```

生成逻辑见 `packages/bruno-electron/src/utils/workspace-config.js:251-301`。

### 2. Collection 成员写在 Workspace 的 `collections` 数组

每个成员至少有 `name` 和 `path`，可选 `remote`。路径会优先相对于 Workspace 根目录保存；Bruno 也允许工作区外的 Collection 使用绝对路径。

- `packages/bruno-electron/src/utils/workspace-config.js:103-180`：成员清洗、相对路径归一化和绝对路径解析。
- `packages/bruno-electron/src/utils/workspace-config.js:352-385`：新增或更新成员并重写 `workspace.yml`。
- `packages/bruno-electron/src/utils/workspace-config.spec.js:27-39`：测试相对路径成员和工作区外绝对路径成员。

因此截图里的 `External` 可以理解为 Workspace 的外部 Collection 成员，而不是另一个 Workspace。

### 3. 新建 Workspace 不会自动新建 Collection

`renderer:create-workspace` 的流程是：创建 Workspace 目录、创建 `collections/` 子目录、写入 `workspace.yml` 和 `.gitignore`，然后打开这个空 Workspace。

- `packages/bruno-electron/src/ipc/workspace.js:63-105`。

Collection 是之后通过独立的“添加/导入 Collection”流程注册到 `workspace.yml` 的。

### 4. 最近打开列表与 Workspace 本身分开保存

Workspace 的业务事实保存在 Workspace 根目录的 `workspace.yml`；最近打开的 Workspace 路径只保存在 Electron 偏好存储的 `workspaces.lastOpenedWorkspaces` 中。

- `packages/bruno-electron/src/store/last-opened-workspaces.js:1-31`。
- `packages/bruno-electron/src/utils/workspace-startup.js:58-105`：启动时读取、校验、排序和清理最近打开路径。
- `packages/bruno-electron/src/ipc/workspace.js:111-138`：打开后把路径加入最近打开列表。

这两层职责不同：删除偏好记录不会删除 Workspace 文件；Workspace 文件被移动或删除后，启动清理会移除失效路径。

### 5. 导入 Workspace 是导入完整的 Workspace 包

Bruno 的导入入口接收 ZIP，解压后要求包内存在 `workspace.yml`，根据 `info.name` 选择目标目录，校验后加入最近打开列表并打开。

- `packages/bruno-electron/src/ipc/workspace.js:400-466`。
- `packages/bruno-app/src/providers/ReduxStore/slices/workspaces/actions.js:1405-1425`。

这不是“扫描任意目录并猜测它是不是 Workspace”；Workspace 身份由 `workspace.yml` 确认。

### 6. 默认 Workspace 是特殊实例

Bruno 另有一个应用级 Default Workspace，路径来自 Electron `userData`/preferences，使用固定 UID `default`；它仍然通过同一类 `workspace.yml` 配置恢复 Collection。

- `packages/bruno-electron/src/store/default-workspace.js:15-18,125-173`。

## 对 Trove 的直接启示

1. Trove 应新增独立的 Workspace 根模型和 `workspace.yml`，不能继续用“选中的目录 + 自动扫描集合”代替 Workspace。
2. `+ → 新建 Workspace` 应创建 Workspace 目录、`workspace.yml` 和空的 `collections` 列表，不自动创建第一个 Collection。
3. `+ → 新建 Collection` 应要求已有 Workspace，并在 Workspace 的成员列表中注册新 Collection。
4. Workspace 的 `collections` 应支持相对路径和外部绝对路径；外部 Collection 应被链接，不应复制或移动源目录。
5. 最近打开 Workspace 可以继续放在应用私有状态中，但不能代替 Workspace 文件本身。
