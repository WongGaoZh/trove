# 代码规范

这些规则来自 Trove 的设计约束和已经发生的返工。写代码、审代码都逐条对照；一条不满足，评论里指出是哪一条。

## 一个变更包含什么

| 规则 | 审查看什么 |
| --- | --- |
| 修复先有一条会失败的测试。 | 把旧代码放回去跑一遍，测试必须红；提交正文写清红在哪。新增行为同理：先写能描述它的测试。 |
| 改动最小。 | diff 只包含这个 issue 需要的文件；顺手重构、格式化、改名拆到另一个提交。 |
| 同类站点一起改。 | 同一种错误出现在多个命令、多个集合路径或多个界面入口时，一次改完并各有一条测试；用 grep 找同名字段和调用点。 |
| 规则只有一处。 | 设计规则回链[首版设计](specification.md)或对应子系统文档，不在任务、README 和代码注释里复制。 |
| 文档与行为同一提交。 | 行为变了，对应的 `docs/implementation/*.md` 或 `specification.md` 在同一提交更新。 |

## 测试

- **不触网。** 单元测试用 `fixtures/` 或在测试内起本地服务；`examples/demo-server.mjs` 只用于手工演示。测试里出现真实域名、真实 Keychain、真实用户目录都算失败。
- **用真实字节。** YAML、请求体、响应头、脚本输出用实际保存过的样本，不用手写的相似结构；`fixtures/yaml-roundtrip` 是基准。
- **测行为，不测实现。** 断言用户或调用方需要的结果；内部重构不应让测试变红，除非字节保真是需求本身。
- **旧代码上会红。** 新测试在 `main` 的旧实现上必须失败；只在新代码上通过，说明它测的是新实现，不是 bug。
- **清理自己。** 测试创建的临时目录、子进程、监听端口在结束时回收；并发测试不共用固定端口和固定临时路径。

## 验收

在本机按顺序跑完，全部通过才算绿：

```sh
pnpm typecheck
pnpm test
pnpm build
cargo test --locked --manifest-path src-tauri/Cargo.toml --workspace
cargo fmt --manifest-path src-tauri/Cargo.toml --all -- --check
cargo clippy --locked --manifest-path src-tauri/Cargo.toml --workspace --all-targets -- -D warnings
pnpm tauri build --bundles app
```

在未安装 GTK 和 WebKit 的 Linux 上，可以独立验证核心库、MCP 和请求契约。需要 Rust、C/C++ 编译工具、pkg-config 和 OpenSSL 开发包。桌面集成与应用打包仍须单独验证。

```sh
cargo test --locked --manifest-path src-tauri/Cargo.toml -p trove-core
cargo test --locked --manifest-path src-tauri/Cargo.toml --workspace --no-default-features
cargo clippy --locked --manifest-path src-tauri/Cargo.toml --workspace --no-default-features --all-targets -- -D warnings
```

- 只跑受影响的包、跳过测试、`#[ignore]`、把 clippy 警告当“已知问题”都不算绿。
- 首次拉 Rust 依赖慢时，先试 `CARGO_HTTP_MULTIPLEXING=false pnpm tauri build --bundles app`；这是环境问题，不改项目或全局 Cargo 配置。
- 本机做不了窗口内点击自动化（`screencapture` 失败、System Events 超时）。需要界面验证时，在提交正文写清人工步骤、实际结果和未覆盖的部分；不把“构建成功”写成“界面已验证”。

## Rust

- **阻塞执行进专用线程。** 顶层执行是阻塞调用，必须通过 `spawn_blocking` 进入；界面桥接不在 Tokio 运行时线程上直接调用。
- **错误分类，不合并。** 连接失败、超时、脚本失败、取消、队满各有独立错误类型；调用方需要区分时不许压成一个字符串。
- **单个集合失败不终止整体。** 加载、工作区导入和保存路径保持 `diagnostics` / `failures` 的语义：一个文件坏了，其他文件照常载入并报告失败原因。
- **保存是原子的。** 同目录临时文件 + rename；保存前校验解析；加载时检测哈希冲突，冲突不覆盖用户内容。
- **集合保真。** 读取 OpenCollection 1.0.0，保存只写用户改动的请求，保持原有字段、顺序和格式；功能改动不重写用户的 YAML。
- **超时语义。** `timeout: 0` 表示等待慢响应；超时覆盖发送与正文读取。
- **脚本失败语义。** 前置脚本失败不发送请求；响应脚本失败保留已收到的响应与日志。
- **凭证。** `secret: true` 只进 Keychain；日志、错误、响应头中的凭证遮蔽后再展示或落盘。

## 前端

- `tsconfig.json` 开启 `strict`、`noUnusedLocals`、`noUnusedParameters`；`pnpm typecheck` 必须通过，不用 `any` 或 `@ts-ignore` 逃逸。
- 界面通过 Tauri 命令与事件（`src-tauri/src/bridge.rs`）取数据；组件不直接发 HTTP，也不直接读写集合文件。
- 请求、响应和日志的展示遵守遮蔽规则；用户集合内容不写入前端日志。
- 折叠、选中、环境选择这类界面状态按集合隔离；跨集合共享的只有调度器和并发信号量。

## 提交

- 标题：`<子系统>: <一句话>`，子系统用 `collection`、`draft`、`execution`、`http`、`script`、`scheduler`、`private`、`bridge`、`gui`、`docs` 之一。
- 正文写四件事：为什么改、改了什么、跑了什么（命令与结果）、什么没跑或没验证。
- 一个提交只做一件事。格式化与行为改动分开；依赖升级单独一个提交，锁文件一起。
- 不提交构建产物、`node_modules`、`dist`、`src-tauri/target`；`pnpm-lock.yaml` 与 `src-tauri/Cargo.lock` 保留。

## 发布

- 版本号三处一致：`package.json`、`src-tauri/tauri.conf.json`、`src-tauri/Cargo.toml`。
- 发布提交必须先满足上面的“验收”；tag 之后不再改代码，要改就发下一个版本。
- 产物：`src-tauri/target/release/bundle/macos/Trove.app`。发布说明写清版本、修复的 issue、升级方式和已知问题。
- 建立 CI 之后，tag 必须等 CI 在该提交上全绿；被下一次 push 取消的运行不算绿。
