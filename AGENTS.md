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
- 发版前的“绿”仍指[代码规范](docs/code-standards.md)里的全部验收命令通过。GitHub Actions 的 macOS 打包成功不等于全面验收或真实窗口测试。

## macOS 打包与发版

- 采用版本 Tag 触发 GitHub Actions（[macos-build.yml](.github/workflows/macos-build.yml)）。普通分支 push 不自动打包；也可从 Actions 手动触发测试构建（工作流需已进入默认分支）。
- 按[代码规范的发布要求](docs/code-standards.md#发布)完成验收，保持 `package.json`、`src-tauri/tauri.conf.json`、`src-tauri/Cargo.toml` 中版本一致。确认目标提交包含打包工作流，再创建与版本匹配的 `vX.Y.Z` Tag 并推送；不得移动或覆盖已发布的 Tag。例如：

  ```sh
  git tag v0.1.2
  git push origin v0.1.2
  ```

- Actions 自动检查版本，构建 Apple Silicon（arm64）和 Intel（x86_64）DMG，检查应用、MCP 可执行文件、签名和磁盘映像，生成 SHA256 校验值。通过后在 Actions 对应运行的 Artifacts 下载；默认保留 14 天。
- 当前打包使用 ad-hoc 签名，未做 Apple 公证，仅作测试安装包；不自动创建或发布 GitHub Release。正式分发前需单独确认签名、公证与真实安装验证状态。

## 完成的标准

一个变更只有在四件事都成立时才算完成：失败测试先在旧代码上红过；验收命令全绿；提交正文写清跑了什么、在哪个提交上跑的、什么没跑；对应的设计或实现文档已更新。
