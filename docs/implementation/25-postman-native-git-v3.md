# Postman Native Git v3 导入

Trove 先将 Postman Native Git v3 集合转换为 bundled OpenCollection 1.0.0 中间文档，再物化为新的目录式 OpenCollection 集合。导入是单向转换，不会在 Postman 源目录中创建、修改或删除文件。

## 使用流程

1. 在 Trove 集合行右键菜单、集合切换下拉菜单，或侧栏 **+** 添加菜单中，选择 **导入 Postman Git v3…**。
2. 选择一个集合目录，或选择 `collections`、`postman`、包含 `postman/collections` 的工作区根目录。Trove 会发现所选目录中的集合：只有一个集合时直接进入确认窗口；多个集合时在确认窗口的 **来源集合** 下拉中切换。集合目录必须包含常规文件 `.resources/definition.yaml`，且根定义的 `$kind` 为 `collection`。
3. 检查转换提示、集合名称和新目标目录。确认导入后，Trove 会在当前工作区创建一个新的 OpenCollection 目录；目标目录必须尚不存在。

在主界面的 **打开工作区** 中选择 Postman Native Git v3 目录时，如果当前已打开 OpenCollection 工作区，Trove 会询问是否导入到当前工作区；否则会提示先打开 OpenCollection 工作区。Postman 源目录不会被当作 OpenCollection 工作区直接打开。

读取阶段只返回允许范围内的 YAML 源文件内容，不写回所选目录。集合定义、请求文件和环境文件会按相对路径排序读取；隐藏目录、`.git`、`examples` 和无关文件会跳过。完成导入后，Trove 会重新加载当前工作区并尝试打开新集合。

## 集合文件与环境发现

典型的 Postman 工作区布局如下：

```text
postman/
├── collections/
│   └── Store API/                         ← 选择集合目录，或选择上层目录
│       ├── .resources/definition.yaml     ← 必需的集合根定义
│       ├── Health.request.yaml
│       └── Orders/
│           ├── .resources/definition.yaml ← 文件夹定义，可选
│           └── List.request.yaml
└── environments/
    └── 02-dev.environment.yaml
```

选择上层目录时，Trove 依次查找所选目录下的 `postman/collections`、`collections` 和一级子目录；只列出包含常规 `.resources/definition.yaml` 的目录，符号链接和非集合目录会被忽略。

Trove 会读取集合根定义、嵌套文件夹定义，以及后缀为 `.request.yaml` 或 `.request.yml` 的请求文件。文件夹结构按相对路径重建；项目名称优先使用 YAML 中的 `name`，缺失时按项目类型回退（集合使用 `Imported Collection`，文件夹/请求使用路径名称），不安全名称会回退并显示提示。

环境从所选集合所属的 Postman 工作区 `environments/` 目录发现；标准的 `postman/collections/<集合>/` 布局会查找同级的 `postman/environments/`。非标准布局也会尝试所选集合父目录中的 `environments/`。只读取 `.environment.yaml` 和 `.environment.yml` 文件。环境接受 `variables` 或 Postman 工作区常见的 `values` 字段；导入后作为 OpenCollection 环境写入新集合。

## 转换范围

| Postman 内容 | 导入行为 |
| --- | --- |
| 集合、文件夹和请求 | 先转换为 bundled OpenCollection 中间文档，确认后写成目录式 OpenCollection；集合及文件夹读取 `definition.yaml`，请求读取 `.request.yaml` / `.request.yml`。 |
| HTTP 请求 | 保留名称、描述、方法、URL、Header、query 参数。Header、query 和认证凭据可使用数组或映射形式；禁用状态会映射为 OpenCollection 的 `disabled`。 |
| 请求体 | 支持 `json` 和 `text`。`none` 或未指定类型不生成请求体；其他类型会跳过并提示。 |
| 认证 | 支持 `bearer`、`basic`、`inherit` 和 `noauth`。认证配置若为数组，只使用第一条并显示提示；其他认证类型或无法识别的凭据会提示并跳过。 |
| 变量和环境 | 支持数组或映射形式的变量、标量值和禁用状态。秘密变量不会复制明文值；环境秘密变量仅保留秘密标记，集合/文件夹秘密变量仍保留变量名但不能写入 OpenCollection 默认配置中的 `secret` 标记，会省略该标记并提示。 |
| 脚本 | 支持 JavaScript 的 `http:beforeRequest` / `beforeRequest` 与 `http:afterResponse` / `afterResponse` 阶段，源码原样写入新集合。 |

Trove 当前不会执行实际转换并写入的文件夹级认证（`inherit` 除外）或脚本；这些配置会显示提示，并阻止受影响文件夹中的子请求执行。请求和集合级支持范围不代表 Postman 脚本运行时兼容。

## 提示与已知限制

- Postman 允许同级请求重名。导入时保留排序后的第一个名称，后续同名项自动追加 ` (2)`、` (3)` 并显示提示，避免物化时文件名冲突。
- 导入确认窗口会列出路径级转换提示。未支持的字段、认证、请求体、脚本阶段或语言，秘密明文以及重复名称等情况可能产生提示；正常 UI 导入中 `examples` 目录和示例文件由读取阶段直接跳过，不进入转换提示；有提示时仍可继续导入。
- Postman 的 `order` 不保留，请求按目录相对路径排序。示例、资源引用（`uses`）、请求设置、路径变量和当前未支持的资源文件不会完整迁移。
- Postman `pm.*` API **不会转换**。脚本源码会保留，并对检测到的 `pm.*` 用法显示提示；必须人工检查 Trove 的脚本 API 和执行语义，不能假定其行为等同于 Postman。
- 导入不会覆盖现有目录，也不会把变更写回 Postman 源目录。需要在 Trove 中继续编辑时，应使用确认窗口展示的新目录式 OpenCollection 目标目录。
- 自动化测试覆盖目录读取、环境发现和转换逻辑；完整的真实窗口点击流程仍需人工验证。
