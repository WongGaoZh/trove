# 21 右键菜单与集合项操作

## 交付范围

Trove 的集合树行、请求页签和请求工具栏现在支持统一的上下文菜单。

- 请求：发送、在 Finder 中显示、复制路径、复制为 cURL、在终端中打开、请求信息、Settings、重新加载、克隆、重命名、删除和关闭页签。
- 文件夹：新建请求、新建子文件夹、运行、展开/折叠、Finder、重新加载、重命名和删除。
- 集合：新建请求、新建文件夹、显示根文件和重新加载。
- 页签：关闭、关闭其他、关闭右侧、关闭全部、重新打开和复制路径。⌘⇧T 或 Ctrl+Shift+T 按关闭顺序重新加载最近 20 个请求，切换工作区后清空。放弃的草稿不会恢复。
- 集合树复制粘贴、拖动移动支持当前工作区内的不同集合。移动前提示新集合的变量、脚本和认证将生效。已打开的源请求有修改、冲突、保存中或执行中时暂缓移动。复制读取磁盘版本。目标同名、符号链接、配置文件、包含非请求附件的目录及递归复制均会被拒绝。

请求和文件夹在侧栏原位重命名，自动选中原名。回车或失焦保存，Esc 取消，空白或原名不写入。输入法组词期间回车不提交。输入框保留系统复制/粘贴菜单。执行中的请求不能关闭、克隆、重命名或删除；包含执行中请求的文件夹也不能删除或批量运行。

## 文件操作契约

`src-tauri/src/collection/mutate.rs` 集中处理用户文件变更。所有集合项参数都必须是集合根下的相对路径；绝对路径、父目录、点路径、空段、反斜杠和控制字符会被拒绝。新建文件使用 create-new 语义，重命名/克隆在目标已存在时失败。

桥接命令包括 `create_request`、`create_folder`、`clone_request`、`rename_request`、`rename_item`、`delete_item`、`reload_collection` 和 `open_terminal`。重命名和克隆由前端 YAML Document API 更新 `info.name` 后，把新的 source 交给 Rust 写入，其他字段和注释保持在原文中。macOS 删除会移入 `~/.Trash`。

`reload_collection` 只替换目标 `Loaded` 的集合快照，调度器、取消令牌、执行历史和私有值存储继续复用；前端据此刷新树，同时保留现有页签和环境选择。

## cURL 粘贴创建

请求 URL 输入框接受普通 URL 或 cURL。识别到 cURL 后，Trove 不会把命令写入当前请求，而是解析并打开确认面板；确认后在当前请求所在文件夹创建新请求并打开新页签。解析器支持方法、位置 URL、`--url`、重复 Header、`-d/--data-raw/--data-binary`、`--get`、shell 引号和续行；JSON Content-Type 生成 `json` body，其他正文生成 `text` body。安全传输选项只显示 warning，未知语义选项会拒绝导入。

## 验证

- `src-tauri/tests/collection_mutations.rs` 覆盖名称/路径安全、新建、克隆、重命名、删除和保格式。
- `src/lib/contextMenu.test.ts` 覆盖菜单模型和路径计算；`src/lib/curl.test.ts` 覆盖 cURL shell quoting。
- 真实窗口点击式验收仍需在本机重建 `Trove.app` 后人工完成；当前环境没有可用的自动截图流程。

## 桌面终端

集合和文件夹菜单可在所选目录打开终端，请求菜单在请求文件所在目录打开。macOS 使用 Terminal，Windows 使用 Windows PowerShell。Windows 通过进程工作目录传递路径，中文、空格和特殊字符不进入命令参数。来自集合加载的 Windows 卷路径和 UNC 路径会去除规范化路径的设备前缀，以便 PowerShell 使用。

Windows 真实窗口与终端启动仍需在目标系统验证。命令构造和无效目录由 Rust 测试覆盖。
