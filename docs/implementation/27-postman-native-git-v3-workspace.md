# 本地 Postman Native Git v3 Workspace 调研

调研目录：`/Users/ssa-user/work/workspace/porsche-work/postman-porshce`。

本记录只读取目录结构和非敏感元数据；没有读取 `.env*`、请求参数、Header 或变量值。

## 实际目录结构

```text
postman-porshce/
├── .postman/
│   └── resources.yaml
├── postman/
│   ├── collections/
│   ├── environments/
│   ├── documents/
│   ├── flows/
│   ├── globals/
│   ├── mocks/
│   ├── sdks/
│   ├── specs/
│   └── untitled folder/
└── scripts/
```

实际没有 `workspace.yml` 或 `workspace.yaml`。

## Workspace 持久化文件

根目录 `.postman/resources.yaml` 内容为：

```yaml
localResources:
  collections:
    - ../postman/collections/Other
    - ../postman/collections/porsche-1
    - ../postman/collections/porsche-dealer-portal
    - ../postman/collections/porsche-portal
    - ../postman/collections/porsche_Login-1
workspace:
  id: <uuid>
```

证据：本地文件 `.postman/resources.yaml:2-10`。

因此 Postman 的 Workspace 模型是：

- Workspace 根目录是 `postman-porshce/`，不是 `postman/` 子目录。
- `.postman/resources.yaml` 保存 Workspace ID 和 Collection 成员路径。
- Collection 成员路径是相对于 `.postman/` 的路径，因此 `../postman/collections/...` 指向 Workspace 根目录下的内容。
- `postman/` 是 Native Git 内容目录，除了 collections 还可以包含 environments、flows、mocks、specs 等资源。

## Collection 成员与文件夹的区别

这个实例的 `resources.yaml` 列出 5 个顶层 Collection：`Other`、`porsche-1`、`porsche-dealer-portal`、`porsche-portal` 和 `porsche_Login-1`。

这些目录的根定义均为 `$kind: collection`，但显示名称可以不同：例如目录 `porsche_Login-1` 的定义名称是 `porsche_Login`，目录 `porsche-1` 的定义名称是 `porsche`。

整个目录共有 67 个 `.resources/definition.yaml`、319 个请求文件和 9 个环境文件；67 个定义包含 Collection 内的嵌套文件夹，不能全部当作 Workspace 顶层 Collection。Workspace 顶层成员应优先以 `.postman/resources.yaml` 为准。

## 空目录观察

`postman/untitled folder/` 当前为空，没有 `.resources/definition.yaml`，所以它既不是 Postman Workspace，也不是 Collection。它只是一个普通目录。

## Trove 的已确定决策

Trove 采用根目录 `workspace.yml` 作为自己的 Workspace 持久化格式；Postman 的 `.postman/resources.yaml` 只在导入时读取，不写入 Trove Workspace：

1. 导入 Postman Workspace 时，读取根目录 `.postman/resources.yaml`，按 `localResources.collections` 取得顶层 Collection 成员和顺序。
2. Trove 新建或物化 Workspace 时，创建根目录 `workspace.yml`；Collection 仍写入各自目录的 `opencollection.yml`。
3. Postman 的 `postman/` 内容目录映射为导入源，不直接成为 Trove 的 Workspace 配置目录。
4. `postman/untitled folder` 不能因为位于 `postman/` 下就自动当成 Collection；必须有 `.resources/definition.yaml` 且根 `$kind` 为 `collection`。
5. 没有 Postman manifest 时，可以把 `postman/collections` 作为兼容性 fallback 扫描目录，但要明确这是降级行为，不能替代 manifest。
6. Postman Workspace 导入支持两种目标：完整导入为一个新的 Trove Workspace，或选择一个/多个 Collection 导入到已有 Workspace。
7. Postman Workspace 的 `postman/environments` 映射为 Trove Workspace 级共享命名环境，不再按 Collection 分散保存。
8. Trove 打开没有 `workspace.yml` 的旧目录时直接生成 manifest；Workspace 的默认删除操作只移除最近打开记录，不删除用户文件。
9. 旧 Collection 环境迁移到 Workspace 级 `environments/` 时，同名同内容合并；同名不同内容不覆盖，保留冲突并要求处理或使用来源前缀。
