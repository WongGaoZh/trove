# Trove（宝匣）— 编码 agent 入口

Trove 是本地优先的 API 客户端：Tauri 2 + Rust + Vue 3 + TypeScript，直接打开 OpenCollection 1.0.0 目录，集合文件保持原样。产品维护按 issue 驱动，流程见[维护流程](docs/maintenance.md)。

## 按任务读文档

- **改任何代码之前**：读 [LESSONS.md](LESSONS.md)。错题本记录已经返工过的错误和对应规则，每条都有提交、issue 或文档证据。
- **写或审一个变更**：按[代码规范](docs/code-standards.md)逐条对照；验收命令只在那里维护。
- **改一个有设计文档的子系统**：先在[子系统索引](docs/subsystems/README.md)找到设计参考与源码入口，读完再动手。
- **处理一个 issue**：按[维护流程](docs/maintenance.md)分诊、复现、修复、发版、回访；循环任务的提示词在[循环任务](docs/loops.md)。
- **查术语与存储决定**：以 [GLOSSARY.md](GLOSSARY.md)、[ADR 0001](docs/adr/0001-opencollection-storage.md) 和[首版设计](docs/specification.md)为准。

## 这个项目的事实

- 需求只从 GitHub issue 进入（`WongGaoZh/trove`）。issue 必须带版本、界面、系统与复现步骤；缺信息就转 `needs-info`。
- 集合是用户的文件：保存只写用户明确改动的请求，原子替换，保持原有字段、顺序和格式；不因功能改动重写 YAML。
- 凭证只进 macOS Keychain；日志、错误和响应头里的凭证必须遮蔽。
- 阻塞执行通过 `spawn_blocking` 进入专用线程，不在 Tokio 运行时线程上直接调用。
- 当前是本机验收，没有 CI。发版前的“绿”指[代码规范](docs/code-standards.md)里的全部命令在本机跑完。

## 完成的标准

一个变更只有在四件事都成立时才算完成：失败测试先在旧代码上红过；验收命令全绿；提交正文写清跑了什么、在哪个提交上跑的、什么没跑；对应的设计或实现文档已更新。
