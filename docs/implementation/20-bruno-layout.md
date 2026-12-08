# 20 Bruno 风格主界面布局

日期：2026-12-01

## 背景

用户以 Bruno 4.4.0 的窗口截图作为目标布局，要求 Trove 按该布局组织界面，并允许在必要时参考 Bruno 开源实现。此次只调整界面布局、信息层级和展示方式，不改变集合加载、保存、执行、脚本和私有值语义。

## 可见结果

- macOS 使用 Overlay 标题栏：左侧工作区名称，中间 Trove，右侧侧栏、搜索和打开工作区按钮。
- 左侧 Collections：搜索筛选、集合/文件夹折叠、请求方法色标；集合与文件夹默认折叠，展开记录按“集合根 + 节点路径”保存在窗口内存中，窗口存续期间切换或重新载入工作区不重置，关闭窗口后恢复为全部折叠；点击集合行打开集合视图但不自动展开，展开通过箭头或点击文件夹行；下方 ENVIRONMENTS 列出当前集合的环境，点击即切换并持久化到最近工作区，激活项显示勾选标记，区域可折叠；底部 API Specs 与 Mock Servers 占位入口。
- 主区顶部：集合切换器、环境选择、保存环境、请求标签和 URL 栏；URL 栏提供方法色标、YAML 入口、历史入口、Send/Cancel。
- 请求页签：标签条固定显示当前集合概览页签，点击左侧请求时追加一个请求页签；再次点击已打开的请求只激活原页签，不重复打开。每个页签独立保存草稿、YAML、响应、日志、子标签、History 与执行状态，切换页签不丢未保存编辑；关闭当前页签后优先激活右侧页签，否则左侧；执行中的页签显示转圈并禁用关闭；重新打开工作区时清空页签。
- URL 栏、Params 和 Headers 的 `{{变量}}` 占位符支持悬停提示：显示变量名、来源（Environment、Request、Collection）和解析后的值；秘密值只显示掩码和说明，非秘密值可一键复制。变量清单由只读命令 `get_variables` 按请求、环境与调度器已提交会话变量合成，切换请求/环境、保存环境或执行完成后刷新；未定义的变量明确提示。
- 请求子标签：Params、Body、Headers、Auth、Vars、Script、Assert、Tests、Docs、File、Settings、History、YAML、诊断。
- Params 支持表格编辑和 Bulk Edit；Auth、Vars、Settings、Docs 只读展示，秘密变量以掩码显示；File 可在 Finder 中显示请求文件；History 读取当前请求的执行记录。
- 点击左侧集合行进入集合视图：Scripts 页可编辑集合级 Pre/Post 脚本，Overview 页显示路径、环境和集合诊断；保存时用 YAML Document API 只改 `request.scripts`，原子写入并检测外部修改。
- Script 标签同时展示集合级 Pre/Post 脚本（来自集合根 `opencollection.yml`，只读）和请求级脚本（可编辑），并说明执行顺序；集合级脚本可在 Finder 中定位。
- 响应区位于请求区下方：Response、Headers、Timeline、Tests；支持自动/JSON/HTML/Text 展示、HTML sandbox 预览、复制正文、状态码、耗时和大小。
- 底部状态栏显示工作区、环境、搜索快捷键和版本；⌘K 打开集合搜索，⌘Enter 发送请求。
- 颜色 token 参考 Bruno 开源 light 主题（MIT）：主色 `#d37f17`，GET/POST/PUT/DELETE 等方法色，侧栏 `#f8f8f8`，边框 `#e5e5e5`。
- 后端 `ItemView` 增加 `method` 字段，`CollectionView` 增加 `scripts`、`root_file`、`source`、`hash` 字段；只用于界面展示与保存，不改变加载语义。

## 明确未覆盖

- Assert 和 Tests 的结果汇总尚未实现，只显示说明。
- API Specs、Mock Servers 尚未实现；请求与集合的 Auth/Vars/Docs/Settings 编辑见 [23 配置编辑器与环境管理](23-config-editors.md)。
- 请求页签现在按最近工作区恢复；关闭有未保存编辑的页签会先确认。表单字段保存到请求 YAML 的行为见 [22 请求表单保存闭环](22-request-form-save.md)。
- 变量悬停提示目前覆盖 URL 栏、Params 与 Headers 的输入框；Body 与 Script 文本域未接入。
- `get_variables` 使用当前已加载的集合快照；通过 YAML 面板修改请求级变量并保存后，悬停提示可能仍显示旧值，重新打开工作区后更新。环境文件与调度器会话变量不受此限制。
- 同一阶段存在多条集合级脚本时，编辑并保存后会合并为一条；未编辑时保留原样。
- Git 分支显示未接入；Bruno 截图中的 `main` 按钮没有对应实现。
- 真实窗口的点击式 E2E 仍受本机截图和 UI 自动化限制，需要人工确认。

## 验证

- `pnpm typecheck`：通过。
- `pnpm test`：16 个测试通过（请求 YAML 文档 3 个、集合 YAML 文档 3 个、变量占位符解析 3 个、请求页签 7 个）。
- `pnpm build`：通过。
- `cargo test --manifest-path src-tauri/Cargo.toml`：全量通过。调度器曾因同 key 任务只互斥、不保证提交顺序而出现 `queued_stateful_request_sees_the_previous_commit` 时序失败；现已改为按 ticket FIFO 排队，并重新验证该回归与全量测试。
- 新增 ENVIRONMENTS 侧栏后重跑：`cargo test` 中既有调度器用例 `queued_stateful_request_sees_the_previous_commit` 在本机偶发失败（单测连跑 5 次失败 3 次，报 `queued request saw stale environment`），其余用例通过；该用例与 `scheduler.rs` 均未在本次改动中修改，失败来自 `submit_stateful` 任务启动顺序不保证按提交顺序取得 key 锁，属既有测试时序问题，本次未修。
- 后续修复：调度器改用按提交 ticket 排序的 FIFO 队列，`queued_stateful_request_sees_the_previous_commit` 已单独通过，随后全量 `cargo test --manifest-path src-tauri/Cargo.toml` 通过。
- `cargo fmt --manifest-path src-tauri/Cargo.toml -- --check`：通过。
- `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`：通过。
- 集合根保存：用真实 `porsche/opencollection.yml` 的临时副本做 YAML Document API 往返，未修改脚本时输出与原文件逐字节一致；只追加脚本内容时其余字段、注释和 `bundled`/`extensions` 保留。
- `pnpm tauri build --bundles app`：通过，产物 `src-tauri/target/release/bundle/macos/Trove.app`（9.30 MiB）。
- 人工验证步骤：启动 `Trove.app`，打开最近工作区或 `~/work/workspace/porsche-work/bruno-porsche`，确认集合树显示方法色标并可折叠；点击集合行进入 Scripts 页，确认集合级 Pre/Post 脚本可见且可编辑；选择请求后确认 URL 栏、子标签、Script 标签中的集合级 Pre 脚本、响应区上下布局、环境选择和 Send 可用。

## 人工验证记录

- 2026-12-01：退出旧实例后重新启动最终 `Trove.app`，进程为 `rust-api-client`，`lsappinfo` 确认 Trove 在前台；工作区沿用最近打开记录，未清空应用数据。
- 用同一套前端代码在无头 Chrome 中注入模拟 Tauri 数据（集合树、25 个 Header、1 条诊断、脚本日志和 HTML 404 响应）做布局检查：标题栏、Collections 侧栏、方法色标、选中文件夹/请求、请求标签、URL 栏、子标签、Params 表格、响应区上下布局和底部状态栏均按预期显示。之后只微调了侧栏宽度（248→268px）、树节点标题提示和 4xx 状态色，不改变结构。
- 集合视图同样用无头 Chrome 模拟确认：点击 `porsche` 集合行后显示集合标签、Scripts/Overview 页、Collection Pre Request 编辑器、Collection Post Response 编辑器和 Save 按钮；未在真实集合上点击 Save，避免未经确认修改用户文件。
- ENVIRONMENTS 侧栏用无头 Chrome 模拟确认：9 个环境全部显示，`03-staging` 高亮并带勾选标记，API Specs/Mock Servers 仍在底部；点击切换与折叠只做了代码检查，未在真实窗口点击。
- 树默认折叠用无头 Chrome 模拟确认：载入含 5 个集合的工作区时只显示集合行、全部箭头朝右；脚本点击 `porsche_Login` 箭头后只展开该集合，文件夹仍折叠；再点 `staging` 箭头才显示其请求。切换工作区不复位展开记录、关闭窗口后恢复默认折叠为内存行为，未在真实窗口验证。
- 变量悬停提示用无头 Chrome 模拟确认（1280×860）：URL 栏悬停 `{{base-url}}` 显示变量名、`Environment` 来源和值 `https://gate.staging.porsche-preview.cn`；`{{Authorization}}` 显示 `Environment` 来源与掩码；`{{request-timeout}}` 显示 `Request` 来源与 `30`；`{{collection-name}}` 显示 `Collection` 来源与 `porsche_Login`；Headers 页悬停 `{{Authorization}}` 同样显示来源与掩码。提示位置、来源色标、复制按钮和秘密值说明均按预期显示，未在真实窗口内悬停验证。
- 请求多页签用无头 Chrome 模拟确认（1280×860）：载入后自动打开首个请求页签；依次点击“登录”“刷新 Token”后标签条显示集合页签加 3 个请求页签，最后点击的请求处于激活态；重复点击已打开的“登录”不新增页签；关闭当前“刷新 Token”页签后激活左侧“登录”；在“登录”页签修改 URL、切到“获取用户信息”再切回，编辑值保留；点击集合页签后标签条仍保留全部请求页签并显示集合脚本页。另用模拟执行事件确认：在“登录”页签发送后切到“获取用户信息”，响应仍写回“登录”页签，当前页签保持空响应。未在真实窗口内点击验证。
- 本机 `screencapture` 仍返回 `could not create image from display`，无法对真实窗口自动截图；真实窗口内的折叠、搜索、集合切换、脚本保存、环境选择、Send、变量悬停和页签点击链路仍需人工确认。
