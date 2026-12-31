# Trove（宝匣）：首版设计

日期：2026-11-28。状态：设计复审完成，可进入第 1 阶段核心验证；尚未开始产品代码实现。用户已授权助手选择剩余技术细节。文档中的运行行为是实现与验收要求，不代表已经通过技术验证。

## 目标与成功标准

通过开发学习 Rust/Tauri，并获得可用于日常 HTTP 调试的 macOS 桌面工具。首个完整验收场景是：业务请求前检查 Token，必要时执行集合内登录请求，响应脚本更新当前环境的 Token，业务请求再使用新值发送。脚本也应能按解析后的 host 补充 Header。

第一版覆盖 HTTP/HTTPS、常用方法、Query、Headers、JSON/JSONC、文本、表单与文件上传，以及 Basic/Bearer/集合认证继承、Cookie、手动代理、超时、重定向和响应/脚本日志展示。GraphQL、WebSocket、gRPC、批量测试运行器和其他格式导入作为后续扩展。

## 技术与边界

| 部分 | 决定 |
| --- | --- |
| 桌面与界面 | Tauri 2、Vue 3、TypeScript、Vite；单主窗口，集合树、请求编辑区、响应区、脚本日志 |
| HTTP 与调度 | Rust、Tokio、reqwest；连接池复用，文件上传和下载采用流式处理 |
| 用户脚本 | QuickJS，经 rquickjs 接入；提供所需 bru/req/res 子集，脚本 API 的实现归 Rust |
| 文件与配置 | OpenCollection YAML；本地应用设置、私有变量与历史放应用数据目录 |
| 编辑 | 表单与 YAML 源码共用一份草稿；请求体和脚本提供代码编辑器，采用按需加载的 CodeMirror 6 |

程序运行时不启动 Node.js 后台进程。前端构建工具与运行时依赖分别管理。Rust 内核不依赖窗口存在，后续可复用到 CLI；首版交付桌面应用。

内部先采用少量职责清楚的模块：集合文件、变量/上下文、请求执行、脚本桥接，以及 Tauri 命令与事件。避免为单个能力增加多层接口和实现类。

## OpenCollection 基线与兼容承诺

以官方仓库提交 `39292cf101c791cad00ff06bc280cc440fe90fcc` 中的 1.0.0 Schema 为基线。官网首页仍标注 0.1，而仓库 README 与 Schema `$id` 标注 1.0.0，因此实施时保存并验证固定快照，不跟随 main 自动变化。

已核对的字段包括：

- 集合根：`opencollection`、`info`、`request`、`config`、`items`、`extensions`。
- 集合默认配置：`request.headers/auth/variables/scripts/settings`。
- 请求：`info`、`http`、`runtime`、`settings`；请求脚本在 `runtime.scripts`。
- 脚本是数组元素，形如 `{type: before-request, code: ...}` 或 `{type: after-response, code: ...}`。
- 命名环境使用 `name` 与 `variables`，变量使用 `name/value`；环境秘密变量可以只声明 `name/secret/type`，实际值不写入共享配置。
- JSON 请求体为 `http.body.type: json` 与字符串 `data`。Schema 没有 `jsonc` 原始正文类型。

首版读写目录式集合，采用 [Bruno 官方目录约定](https://github.com/usebruno/bruno-docs/blob/main/opencollection-yaml/overview.mdx)：根文件 `opencollection.yml`、命名环境 `environments/<name>.yml`、文件夹配置 `folder.yml`、请求 `<request>.yml`。这是所选工具生态的目录约定，不能仅从 JSON Schema 推导。支持集合、文件夹和请求的前置与响应脚本。前置脚本按集合、外层文件夹、内层文件夹、请求的顺序执行，响应脚本按相反的层级执行。同一层级的同阶段脚本保持声明顺序。已有 `.yaml` 请求可读，创建新文件统一用 `.yml`；文件扫描跳过 `.git` 等非集合目录。

```text
my-collection/
├── opencollection.yml
├── environments/
│   └── dev.yml
├── _auth/
│   └── APP登陆.yml
└── dealers/
    └── 获取特定经销商.yml
```

上述 `environments/` 是 OpenCollection/Bruno Collection 目录的兼容存储约定。Trove 将目录作为 Workspace 打开后，运行时只使用 Workspace 根目录的 `environments/` 作为共享命名环境；Collection 目录下的环境文件仅在根级环境目录尚未建立时参与一次性兼容迁移，之后不再作为 Collection 级运行时环境。

构建执行模型时将目录内容组装为 Schema 可验证的集合：环境文件映射到 `config.environments`，请求和文件夹映射到 `items`。同时保留物理路径索引，`bru.runRequest("_auth/APP登陆")` 指向上述请求文件。Schema 校验之外还检查实际执行所需的字段，防止把一个结构宽松但没有 URL/method 的对象当成可执行请求。对应官方夹具与文件加载契约检查属于第 1 阶段验收项。

合法但尚未支持的可执行字段，例如外部秘密源、运行时 actions、OAuth2 或测试脚本，加载时给出具体路径，阻止受影响请求执行。文档、示例等非执行字段可保留并展示能力提示。格式兼容、脚本 API 兼容和行为兼容分开列出；不宣称完整兼容 Bruno。

未知字段或未支持字段在编辑保存时保留；影响执行且无法确定含义的配置不静默忽略。应用私有偏好不随意塞进标准请求字段。

## 请求执行与脚本

```mermaid
sequenceDiagram
  participant UI as 桌面界面
  participant Run as Rust 执行器
  participant JS as 脚本上下文
  participant HTTP as HTTP 客户端
  UI->>Run: 发送请求，绑定集合与环境
  Run->>JS: 集合、各层文件夹、请求前置
  JS->>Run: await bru.runRequest(登录路径)
  Run->>JS: 子请求集合、各层文件夹、请求前置
  Run->>HTTP: 解析最新变量，发送登录请求
  HTTP-->>Run: 登录响应
  Run->>JS: 子请求、各层文件夹、集合响应
  JS->>Run: 更新绑定环境中的 Token
  Run-->>JS: 返回子请求结果
  JS-->>Run: 父请求前置脚本完成
  Run->>HTTP: 解析最新变量，发送业务请求
  HTTP-->>Run: 业务响应
  Run->>JS: 请求、各层文件夹、集合响应
  Run-->>UI: 响应与执行日志
```

每一层脚本独立执行，不依赖不同脚本中的顶层 let/const 共享；通过变量 API 交换数据。Header 名按大小写不敏感比较；存储采用有序列表以保留重复 Header，`getHeaders()` 是便捷视图，`headerList.each` 提供完整遍历。

首批 API：`bru.getEnvVar/setEnvVar/getVar/setVar/interpolate/runRequest`，`req.getUrl/getHeaders/getHeader/setHeader/headerList.each`，`res.getStatus/getHeaders/getBody/getText`，以及 console 的日志方法。`getBody()` 在 JSON 响应上返回解析结果，其他文本返回字符串；`getText()` 返回解码后的原始文本。读取与解析发生在脚本线程，采用有上限的按需缓存；只读取 status 不自动加载完整正文。`runRequest` 返回结果的 body 同样按需读取，超限时抛出明确错误。具体返回类型形成一份有版本的脚本 API 契约。

`req.getUrl/getHeaders` 返回当前请求草稿，可能含占位符；脚本需要解析值时显式插值。集合 Header 与认证继承先构建到请求草稿，脚本可检查或覆盖；脚本结束后才进行最终变量解析与认证值生成。显式请求 Header（包括脚本设置的 Header）优先于自动生成的认证 Header。

`bru.runRequest` 通过集合根相对路径寻找请求，不依赖可能重复的显示名；返回 Promise，结果至少包含 status、headers、body。拒绝集合根外路径；同名歧义与不存在路径给出明确错误。一次调用等待子请求所有响应脚本结束，因此父请求恢复时能看到更新后的环境变量。

子请求执行完整脚本流程。登录请求通过自身路径或明确请求标识跳过自动登录分支，其他公共 Header 处理照常执行。当前活跃调用链出现重复请求身份即报错，另限制最多 8 层请求；顺序重复调用已结束的请求不算循环。

为避免父脚本等待子请求时重入同一 JS 运行时的锁，父子请求各使用独立运行时，由 Rust 上下文共享环境状态。子请求不进入顶层排队队列；上下文锁只用于短暂读取/提交数据，绝不跨 JS 或网络 await 持有。每个活跃顶层执行链由一个专用脚本工作线程承载，该线程驱动异步运行时与嵌套 JS 上下文；全局最多两个活跃工作线程，结束后释放。JS 求值不在界面线程或 Tauri 的共享异步执行线程直接运行。

首版一条调用链同一时刻只允许一个活跃的叶子请求。同一个脚本在前一个子请求结束前再次调用 `runRequest` 会立即报错，包含 `Promise.all` 发起并列子请求的情况；嵌套的父子等待允许存在。脚本返回时如仍有未完成的宿主调用，则取消这些调用并报告遗漏等待，不把它们变成后台请求。该约束必须通过执行器检查，不依赖用户遵守写法。

HTTP 非 2xx 仍返回响应。网络失败、脚本未捕获异常、插值或正文错误停止后续步骤；可捕获错误按脚本逻辑处理。父请求在前置阶段失败时不发送；响应脚本失败时保留已经收到的响应并展示失败阶段。自动登录脚本须主动验证有效 Token，失败时抛错。

## 环境、变量与 JSONC

环境身份以集合和环境标识共同确定。点击发送时绑定该身份，界面后续切换不影响已有执行链。子请求继承同一环境，更新立即可见。

普通插值按以下优先级从高到低解析。

当前执行链临时变量 → 当前环境会话变量 → 当前环境私有保存值 → 环境文件值 → 请求文件变量 → 集合默认变量。

`bru.getVar/setVar/deleteVar` 操作当前执行链的临时变量。父请求与通过 `bru.runRequest` 调用的子请求共享这些变量，子请求返回后父脚本可以读取登录码和 Token。独立发送的请求各有自己的临时变量。跨请求共享的环境值通过 `bru.getEnvVar` 读取，`bru.setEnvVar` 写入会话层。

显式占位符 `{{process.env.NAME}}` 从集合根目录的 `.env` 只读加载，不回退到操作系统环境变量。工作区与集合同名环境的补齐规则见[变量与草稿](implementation/03-variables-draft-jsonc.md)。

点击发送时保存当前请求草稿快照；执行链启动时固定集合配置和子请求定义的版本，编辑文件不会悄悄改变正在执行的链。环境变量不冻结，排队请求开始执行时可读到前一请求更新的 Token。环境在执行期间重命名时仍以稳定身份关联；删除正在使用的环境需等待执行结束。

缺失变量明确报错，不发送含未解析占位符的请求。变量循环引用检测并报错，递归展开最多 8 次。空字符串与不存在是不同状态。跨应用启动保留需显式保存；秘密值保存在 macOS Keychain，其他私有值在应用数据目录。日志、错误、响应正文和普通响应头值遮蔽已知秘密及 `.env` 引用值；`Authorization`、Cookie、`Set-Cookie`、`Proxy-Authorization`、`X-OMP-Token` 和 `X-JWT-Token` 响应头始终遮蔽。

JSONC 仍以标准 JSON 正文字符串保存。发送阶段按词法区分注释、JSON 字符串与完整值占位符：去除注释、展开变量，再校验标准 JSON。字符串内部插值进行 JSON 转义；完整值占位符必须能形成合法 JSON 值。保留未修改的数字字面量，避免大整数精度丢失。`bru.interpolate` 是普通字符串插值，JSON 正文的上下文转义由正文渲染器负责。URL 与 Header 不套用 JSON 转义。

JSONC 是本工具的编辑行为，不能据此承诺其他工具也会自动去除正文中的注释。

## 并发、取消与资源限制

同一集合与环境的顶层请求按发送顺序串行执行；不同环境可以独立执行，全局同时活跃的顶层执行链默认最多 2 条。子请求在所属链内执行，避免等待自己所在队列导致死锁。全局排队请求最多 100 条，队列满时明确提示。

取消顶层请求会终止其子请求、尚未完成的网络操作和脚本，并阻止后续变量写入。每条链携带执行标识和取消状态，JS 中断回调读取独立原子标记，无需先取得正在执行的 JS 运行时锁。取消确认与环境提交通过同一短临界区排序：提交时检查执行标识和取消状态，取消确认后的过期回调不得更新环境；正在提交的更新若先完成则属于已提交值，不回滚。UI 发出取消指令后显示正在取消，确认工作线程停止后才显示已取消并释放同环境队列。只调用 Tokio task abort 或包一层 async timeout 不能作为 JS 已停止的证明。已完成的远程请求不回滚。取消排队请求不会启动它。

默认 HTTP 超时 30 秒，覆盖连接、响应 Header 和正文读取；配置正数以毫秒解释。`timeout: 0` 表示该次 HTTP 不设总超时，仍可手动取消。缺省或 inherit 使用上层/应用默认值。脚本主动执行预算默认 5 秒，只有 JS 已经让出执行权并等待受管子请求时才暂停该预算；仅仅创建一个子请求 Promise 不暂停预算，`const p = bru.runRequest(...); while (true) {}` 仍须超时。无限循环由引擎中断检测终止，超时/取消后整条链停止，不允许被脚本 catch 后恢复网络发送。

每个 JS 运行时默认 32 MiB 堆限制，嵌套深度限制与全局执行链数量共同约束总资源。此值是应用策略，不代表实际常态占用或完整进程内存上限。脚本没有默认文件、进程、npm 模块访问；请求发送统一通过 Rust 能力桥接。

响应正文流式写入临时文件，普通预览默认最多读取 2 MiB，超出可按需查看或另存。脚本显式读取完整响应最多 16 MiB，超限给出说明，避免悄悄截断后当完整 JSON 使用。普通缓存单次响应最多 64 MiB，整个缓存最多 100 MiB，计入正在接收和被脚本占用的文件；边读取边检查累计解码字节数，不能只检查 Content-Length。配额不足且无法淘汰空闲文件时停止接收并报告错误，保留响应状态并标记正文不完整，不把部分正文交给脚本当作成功结果。用户主动另存的大文件流式写入指定文件，不进入正文缓存，但仍受网络超时和取消控制。

执行记录保留最近 50 次元数据。每条链的日志最多 1,000 条且最多 1 MiB，达到任一限制就淘汰旧条目并显示已省略提示；全局日志缓存最多 5 MiB。用户另存的文件不自动删除。历史与临时文件不进入集合目录。

## HTTP 行为

本工具的执行约定是：无认证模式保存为省略 `http.auth`，不新增 Schema 未列出的 `auth: none` 或 `type: none`；`auth: inherit` 显式向集合默认认证查找，未找到则不自动生成认证 Header。这是本工具明确约定，不能把字段可省略误称为 Schema 已规定默认继承。首版发现文件夹级认证配置时提示未支持，避免误发错误凭证。Basic/Bearer 使用规范对象，Bearer 字段存原始 Token，自动加前缀。手工 Authorization Header 优先，无认证模式不自动删除手工 Header 或脚本主动设置的 Header。

TLS 默认验证证书与主机名，支持配置私有 CA 文件；首版不提供 mTLS 导入，遇到 clientCertificates 给出未支持提示。Cookie 按集合与环境隔离，遵循域、路径、Secure 等规则，默认只在当前会话内保留。代理按集合配置读取，连接配置可用环境变量插值；支持直连、手动 HTTP/HTTPS 代理与系统代理继承（读取操作系统代理及 HTTP_PROXY/HTTPS_PROXY/NO_PROXY，未配置时直连）。

重定向默认最多 5 次。同源保留认证，跨源默认不转发 Authorization 及已知凭证 Header；显式 `forwardAuthorizationHeader: true` 只改变 Authorization 转发策略，不强制转发其他秘密 Header。Cookie 在每个目标重新按规则筛选，客户端证书也不向其他目标复用。实现以本地重定向服务器验证实际发出的 Header，不能只依赖客户端库的默认行为。

URL 只在组件边界编码，避免重复编码已有 `%xx` 和把整条 URL 编码；参数保留有序多值。重复 Header、空值、disabled 字段、Content-Type 与 multipart boundary 必须有明确行为与测试。

## 文件编辑与保存

表单与 YAML 共用一份带版本号草稿。源码无效时保留原始文本并展示行列错误，禁止以不完整表单覆盖它。保存使用临时文件与原子替换，检测外部文件变更；冲突时保留两份内容并提示处理。

YAML 编辑采用浏览器可运行的 [`yaml@2` Document API](https://eemeli.org/yaml/)，修改文档节点并保留注释、未知字段及正文/脚本的字符串值。该库用于网页编辑，不要求 Node.js 运行时。文件读写、执行前解析与语义校验归 Rust，解析可采用 [saphyr](https://docs.rs/saphyr/latest/saphyr/)；Rust 不通过重新序列化执行对象来覆盖源文件。

不承诺所有空白和引用风格逐字节不变，保存格式应稳定，修改一个字段不应无故重排全部字段或改变未编辑的请求体/脚本内容。第 1 阶段用带注释、多行正文、未知字段的实际文件验证往返保存，并比较编辑前后语义与差异；验证失败前不交付有损表单保存功能。具体依赖版本在此验证后锁定。

项目名 Trove（宝匣），项目目录为 `rust-api-client`（GitHub 仓库名 `trove`）。设计文档和后续产品代码都放在该目录，进入实现前检查已有文件与仓库规则。

## 实施顺序与验证

1. **核心验证**：固定 Schema 与目录夹具；验证 YAML 修改保留内容；Rust 调用 JS，JS await Rust 子请求，环境更新回到父请求可见；证明嵌套无死锁、忙循环可被取消且不会继续写入环境。此阶段处理最大技术不确定性，通过后再扩展界面与完整 HTTP 功能。
2. **HTTP 内核**：本地回显、登录和重定向服务；实现变量、JSONC、Header/Auth、网络错误与超时，形成不依赖界面的执行流程。
3. **最小桌面闭环**：集合树、环境切换、请求编辑、发送/取消、响应与日志，运行用户提供的 Header 与自动登录场景。
4. **日常功能**：表单/文件、Cookie、代理、私有值保存、YAML 源码编辑与文件冲突处理。
5. **交付与测量**：macOS release 构建和本地安装包，记录真实集合下的启动时间、整个进程树内存及大响应表现。

Rust 核心测试覆盖变量优先级/缺失/循环、JSONC 与转义及大整数、重复 Header、Token 更新可见性、循环检测和环境隔离；本地集成测试覆盖登录链路、401 响应、网络故障、跨源重定向、取消与文件保存。额外验证并列子请求被拒绝、未等待宿主调用被终止、创建子请求后忙循环仍超时、取消与变量提交的竞态、无 Content-Length 响应的缓存配额，以及外部编辑不会改变已启动的请求。桌面关键流程至少验证一次真实 UI 操作；Rust 核心目标覆盖率 80% 以上，覆盖率与场景验收同时报告。

性能比较采用相同机器、同规模集合、相同打开请求数与响应大小，对比 release 版本和 Bruno；计入 WebView 等子进程，报告空闲、加载集合、自动登录和大响应场景，不预先承诺降幅。

每个阶段产出可运行的结果，并附运行方式、关键调用路径和本阶段涉及的 Rust 概念，例如所有权、错误处理、异步与 JS 桥接。学习材料围绕实际代码编写，随实现创建，不提前复制一套与实现脱节的教程。

## 证据与实现检查点

- [固定 OpenCollection Schema](https://github.com/opencollection-dev/opencollection/blob/39292cf101c791cad00ff06bc280cc440fe90fcc/packages/oc-schema/src/opencollection.schema.json) 与 [官方仓库说明](https://github.com/opencollection-dev/opencollection)；[Bruno 官方文件存储约定](https://github.com/usebruno/bruno-docs/blob/main/opencollection-yaml/overview.mdx)。Schema、官方文档样例和实际执行语义可能存在不同步之处：以固定 Schema 校验文件结构，以明确的支持清单和契约检查验证行为。
- [Tauri 进程模型](https://v2.tauri.app/concept/process-model/)、[Vue TypeScript](https://vuejs.org/guide/typescript/overview.html)、[reqwest](https://docs.rs/reqwest/latest/reqwest/)、[rquickjs AsyncRuntime](https://docs.rs/rquickjs/latest/rquickjs/struct.AsyncRuntime.html)。依赖版本在建仓编译验证时锁定，不从不同版本的 latest 文档拼接 API。
- YAML 保留注释编辑与异步 JS 嵌套是前置验证项。技术验证不通过时先调整局部实现选择，再更新设计，不把未验证的桥接行为当成已经可用。
- [Tokio 阻塞任务与取消限制](https://docs.rs/tokio/latest/tokio/task/fn.spawn_blocking.html)；[rquickjs 引擎中断](https://docs.rs/rquickjs/latest/rquickjs/struct.AsyncRuntime.html)。专用脚本线程、引擎中断与环境提交检查需要一起验证。
