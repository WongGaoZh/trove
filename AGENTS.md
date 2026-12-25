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
- PR 与 main 的 CI 自动执行[代码规范](docs/code-standards.md)中的前端类型检查、单元测试、构建、Rust 测试、格式化和 Clippy；打包成功不等于全面验收或真实窗口测试。

## macOS 打包与发版

- 采用版本 Tag 触发 GitHub Actions（[macos-build.yml](.github/workflows/macos-build.yml)）。普通分支 push 不自动打包；也可从 Actions 手动触发测试构建（工作流需已进入默认分支）。
- 按[代码规范的发布要求](docs/code-standards.md#发布)完成验收，保持 `package.json`、`src-tauri/tauri.conf.json`、`src-tauri/Cargo.toml` 中版本一致。确认目标提交包含打包工作流且 main CI 在该提交上成功（Tag 工作流也会自动校验），再创建与版本匹配的 `vX.Y.Z` Tag 并推送；不得移动或覆盖已发布的 Tag。例如：

  ```sh
  git tag v0.1.2
  git push origin v0.1.2
  ```

- [独立 CI](.github/workflows/ci.yml) 在 PR 和 main push 执行测试；只有受信任的 main CI 写入按架构、工具链、锁文件隔离的 pnpm/Cargo 下载缓存与 Rust release 中间产物缓存（预编译不生成 DMG）。Tag 打包只恢复缓存，缓存未命中不影响正确性。
- Actions 自动检查版本，构建 Apple Silicon（arm64）和 Intel（x86_64）DMG，检查应用、MCP 可执行文件、签名和磁盘映像，生成 SHA256 校验值。双架构全部通过后再次核对校验值，生成合并的 Release 资产；Actions Artifacts 默认保留 14 天。
- 只有真实版本 Tag 的成功构建会创建未发布的 GitHub Release 草稿，包含两个 DMG 和 SHA256 清单；手动测试构建不创建草稿，也不会覆盖已存在的 Release。人工确认后才能公开发布，发布后的 Release 资产不受 Actions Artifacts 14 天期限影响。
- 当前打包使用 ad-hoc 签名，未做 Apple 公证，仅作测试安装包。正式分发前需单独确认签名、公证与真实安装验证状态。

## 完成的标准

一个变更只有在四件事都成立时才算完成：失败测试先在旧代码上红过；验收命令全绿；提交正文写清跑了什么、在哪个提交上跑的、什么没跑；对应的设计或实现文档已更新。
