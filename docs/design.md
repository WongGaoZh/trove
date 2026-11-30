# Rust API 桌面工具：设计讨论

日期：2026-11-28

状态：设计已收敛并完成复审，可进入核心验证，尚未开始产品代码实现。用户已授权其余技术细节按助手建议决定。完整执行规则、默认值和交付顺序见 [首版设计](specification.md)。

## 已确认的动机

用户希望通过开发学习 Rust 与 Tauri，并产出自己愿意日常使用的工具。现有 Bruno 已基本满足使用需求，因此学习成果与真实场景可用性是主要目标；内存和速度是需要测量的优化指标，不是立项的唯一理由。

## 已确认的范围

- 提供 Tauri 桌面应用与网页界面。
- 第一阶段重点学习 Rust 核心能力，界面先做到简洁可用。
- 第一版在 macOS 开发、验证和日常使用，架构保留跨平台能力。
- 集合存储采用 OpenCollection YAML，替代此前的自定义 JSON 方案；以本地目录组织，适合 Git 管理。首版以官方 1.0.0 Schema 的固定快照为基线，具体支持范围见首版设计。
- 支持环境变量、JavaScript 前置与响应脚本，允许迁移到自己的脚本 API。
- 完成请求编辑、环境选择、变量解析、前置脚本、Rust HTTP 执行、响应展示与响应脚本保存 Token 的闭环。
- 以用户提供的自动登录场景检验嵌套请求与状态共享：业务请求发现 Token 过期，调用集合内登录请求，登录响应脚本更新 Token，随后业务请求使用新值发送。
- Bruno/Postman 导入按后续实际需要补充。
- 首版支持集合级与请求级脚本，顺序为：集合前置 → 请求前置 → 使用最新变量解析请求并发送 → 请求响应 → 集合响应。脚本内提供显式变量插值 API。
- 脚本写入变量后立即在当前命名环境生效，不影响其他环境；默认仅保留到应用退出。跨启动保留通过显式保存到本地私有文件完成。
- JSON 请求体允许 JSONC 注释；编辑和保存时保留注释，发送前由解析器转换为标准 JSON。语法有误时定位报错，不发送该请求。
- 子请求执行完整的集合级、请求级前置与响应脚本流程；自动登录脚本自行识别登录请求并跳过自动登录分支。执行器检测当前调用链中的循环调用并报错终止，避免无限递归。
- 一次顶层请求与其子请求始终绑定开始执行时选择的环境；界面切换环境只影响之后启动的请求。绑定环境身份而非冻结变量值，登录响应对该环境的 Token 更新对父请求立即可见。
- 未捕获的网络失败或脚本异常停止后续执行，并展示失败位置；HTTP 400/401/500 等状态仍作为响应返回，允许查看与执行响应脚本。自动登录脚本检查 Token，无有效 Token 时主动抛错；脚本自行捕获错误后按其后续逻辑继续。
- 请求编辑以可视化表单为主，同时支持 YAML 源码编辑；二者保存到同一请求文件，切换时先校验，避免无效源码覆盖正常配置。
- 首版支持 HTTP/HTTPS 常用方法、Query、Headers、JSON/JSONC、文本、表单与文件上传；支持无认证、Basic、Bearer、集合认证继承、Cookie 管理、手动代理、超时和重定向。
- 响应展示包含状态、耗时、Headers、正文与脚本日志；GraphQL、WebSocket、gRPC 和批量测试运行器列入后续版本。
- 前端采用 Vue 3、TypeScript 与 Vite，负责表单、集合树和状态展示；HTTP、变量和脚本执行集中在 Rust。
- 脚本采用 QuickJS/rquickjs，先提供用户实际使用的 bru、req、res API 子集。
- 同一集合、同一环境的顶层请求串行执行，子请求直接在当前调用链执行；不同集合或环境独立排队，并限制同时活跃的顶层执行链数量。
- 首版拒绝同一调用链中的并列子请求，使用专用脚本线程与引擎中断处理超时/取消，并为环境提交、正文和日志缓存设置明确边界；具体规则和验证案例见首版设计。

## 已确认的文件格式：OpenCollection YAML

用户确认采用 OpenCollection，使用其 YAML 结构组织请求。选择理由与权衡见 [ADR 0001](adr/0001-opencollection-storage.md)。采用文件规范不自动意味着完整支持 Bruno 的脚本 API 或全部执行行为，具体兼容范围需要逐项定义。

- 推荐每个请求一个 YAML 文件，请求体和脚本通过多行字符串保存。
- YAML 作为文件格式与请求体作为 JSON 是两个独立层面；不能因外层是 YAML 就认为内部 JSON 自动支持注释。
- 用户已确认保留请求体中的 JSONC 注释；文件仍使用标准 `body.type: json`，不添加未经规范支持的 `jsonc` 类型。本工具的处理规则见首版设计。
- 认证继承、超时、重定向及 YAML 保存策略见首版设计。

## 已收敛的技术细节

用户授权后，以上细节已由助手确定并集中写入 [首版设计](specification.md)，包括变量优先级、取消与超时、TLS/Cookie/代理、文件保存及性能测量。项目名定为 Trove（宝匣）；项目目录为 `rust-api-client`（GitHub 仓库 `trove`），设计文档和后续产品代码在该目录维护。

## 请求格式调研（已选 OpenCollection，其余作为参考）

- OpenCollection：已有 YAML 集合规范，与用户提供的文件结构一致，可评估支持子集。
- [Postman Collection](https://schema.postman.com/)：有正式发布的集合 Schema，可作为导入来源；兼容文件结构与实现其脚本 API 是两项不同工作。
- [JetBrains HTTP Client](https://www.jetbrains.com/help/idea/exploring-http-syntax.html)：接近原始 HTTP 的文本格式，支持前置与响应脚本。`.http` 在不同工具中存在语法和行为差异，兼容时需要指明具体方言。
- [Hurl](https://hurl.dev/docs/request.html)：以文本描述请求，结合响应捕获与断言，可参考其请求串联方式；不能因此认为能直接运行用户现有 JavaScript 脚本。
- [OpenAPI](https://openapis.org/what-is-openapi/)：主要描述接口契约，适合作为生成集合的导入来源；不会自动提供本工具所需的任意 JavaScript 前置脚本执行约定。

YAML/JSON 是序列化语法；集合规范定义文件结构；脚本 API 与执行顺序属于运行语义。三者应分别决定。

## 已查证的参考

- [Bruno 网页界面依赖](https://github.com/usebruno/bruno/blob/main/packages/bruno-app/package.json)
- [Bruno Electron 层依赖](https://github.com/usebruno/bruno/blob/main/packages/bruno-electron/package.json)
- [Bruno 脚本包依赖](https://github.com/usebruno/bruno/blob/main/packages/bruno-js/package.json)：已有 QuickJS 相关依赖，不能把采用 QuickJS 本身视为性能改善的证明。
- [Bruno 脚本 API](https://docs.usebruno.com/testing/script/javascript-reference)：集合级前置脚本调用 runRequest 有递归风险。
- [Tauri 进程模型](https://v2.tauri.app/concept/process-model/)：使用系统 WebView，安装包大小和运行内存需要分别评估。
- [rquickjs](https://docs.rs/rquickjs/latest/rquickjs/)：Rust 与 JavaScript 值及异步操作之间的桥接候选。
- [OpenCollection](https://www.opencollection.com/)：官方展示了用户提出的 YAML 请求结构。
- [JSONC](https://jsonc.org/)：JSON 的带注释扩展，可作为编辑格式参考；发送给 JSON 接口前需要转换为有效 JSON。

## 文档边界

本项目当前仅有设计材料，尚未开始产品代码实现。文档已迁移到用户指定的项目目录，后续实现沿用该位置。术语见 [GLOSSARY.md](../GLOSSARY.md)。已确认的存储格式记录在 ADR，具体执行与验收要求以首版设计为准。
