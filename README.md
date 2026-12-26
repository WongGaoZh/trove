# Trove（宝匣）

本地优先的 API 客户端：Tauri 2、Rust、Vue 3、TypeScript、Vite，使用 pnpm 管理前端依赖。

Trove 直接打开 OpenCollection 1.0.0 目录，也可以一次导入多个集合的上级目录；支持命名环境、前置/响应脚本、自动登录子请求、Cookie、代理与本地 HTTP 执行。集合文件保持原样，不改变现有 Git 工作流。

## 开发环境

- macOS 与 Xcode Command Line Tools。
- Rust stable，由 `rust-toolchain.toml` 声明，附带 rustfmt、Clippy。
- Node.js `^20.19.0 || >=22.12.0` 与 pnpm；pnpm 版本记录在 `package.json`，前端与 Rust 的依赖分别由 `pnpm-lock.yaml`、`src-tauri/Cargo.lock` 锁定。

Rust 使用官方 rustup 安装在用户目录。如果当前终端还找不到 `cargo`，先执行：

```sh
source "$HOME/.cargo/env"
```

## 启动桌面应用

```sh
cd /path/to/trove
pnpm install --frozen-lockfile
pnpm tauri dev
```

启动后在模板窗口输入名字并点击 **Greet**，可验证真实 Rust 命令返回的问候。

`pnpm dev` 只启动 Vite 网页预览；调用 Rust 命令时使用 `pnpm tauri dev` 打开的桌面窗口。

## 示例集合与本地服务

仓库提供 `examples/demo-collection` 和本地回显/登录服务：

```sh
pnpm demo:server
```

另开终端启动应用，选择 `examples/demo-collection`。`dealers/list` 会先通过 `_auth/APP登陆` 获取 Token，再用新 Token 请求 `/dealers`。

打开目录时也可以选择多个集合的上级目录（如 `~/Documents/bruno`）：应用会扫描一级子目录，把所有含 `opencollection.yml` 的集合一起载入，按集合分组显示并在集合之间分别记忆环境。

新建集合时填写集合名称和文件夹名称；目标空文件夹已存在（忽略 `.DS_Store`）时会直接复用，非空时会创建带序号的新文件夹，不覆盖已有文件。

导入 Postman Native Git v3 时，在集合行右键菜单、集合切换下拉或侧栏 **+** 添加菜单选择 **导入 Postman Git v3…**，并选择单个包含 `.resources/definition.yaml` 的集合目录；也可以选择 `postman`、`collections` 目录或工作区根目录，由 Trove 列出其中的集合供选择。导入器不写回所选源目录，只读取允许的源文件，并尝试发现工作区的 `environments/` 文件；确认后会在当前工作区创建新的 OpenCollection 集合。支持范围与警告见[导入说明](docs/implementation/25-postman-native-git-v3.md)。

请求的 Auth / Vars / Settings / Docs 和集合的 Auth / Vars / Settings / Headers 可以在界面里编辑并保存；环境支持新建、重命名、删除和变量编辑；文件夹右键可编辑文件夹级 Header / Vars。最近工作区会恢复打开的请求页签。集合目录被外部工具改动、新增或删除文件后，Trove 会在防抖后自动刷新集合树，同时保留未保存的草稿和配置编辑。

## 检查与构建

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

macOS 应用产物位于 `src-tauri/target/release/bundle/macos/Trove.app`。默认构建 `pnpm tauri build` 则使用 Tauri 配置中的平台打包目标。

本机首次下载 Rust 依赖时，Cargo 的 HTTP/2 多路复用速度较慢。遇到同样情况可临时执行下面的命令；它仍使用官方依赖源，不修改项目或全局 Cargo 配置：

```sh
CARGO_HTTP_MULTIPLEXING=false pnpm tauri build --bundles app
```

## MCP headless server

Trove 提供独立的 stdio MCP server。它直接向 MCP 主代理暴露结构化工具，不需要桌面窗口运行。详细设计见 [MCP 设计](docs/design-mcp.md)。

在「设置 → MCP」选择当前或最近工作区并保存共享。默认只读，可独立开启编辑、执行。升级后重新安装命令并重启一次 MCP 服务，之后授权更改从下一次工具调用生效。高级手动别名保留完整权限，同一集合若通过其他别名共享，权限互不覆盖。

配置示例中 demo 为只读共享。

```json
{
  "workspaces": {},
  "shared": {
    "demo": {"path": "/absolute/path/to/workspace", "edit": false, "run": false}
  }
}
```

启动：

```sh
cargo run --manifest-path src-tauri/Cargo.toml --bin trove-mcp -- /absolute/path/to/trove-mcp.json
```

当前提供只读与执行工具：`trove.list_workspaces`、`trove.resolve_workspace`、`trove.list_collections`、`trove.list_requests`、`trove.get_request`、`trove.list_environments`、`trove.run_request`；写工具：`trove.create_request`、`trove.update_request`、`trove.rename_request`、`trove.move_request`、`trove.clone_request`、`trove.delete_request`、`trove.create_folder`、`trove.create_collection`、`trove.save_folder_config`、`trove.save_collection_source`、`trove.create_environment`、`trove.delete_environment`、`trove.save_environment_source`。

## 目录与入口

```text
rust-api-client/
├── src/
│   ├── main.ts                 # Vue 入口
│   └── App.vue                 # 官方模板界面与 invoke 示例
├── src-tauri/
│   ├── src/main.rs             # 桌面进程入口
│   ├── src/lib.rs              # Tauri Builder 与命令注册
│   ├── src/bridge.rs           # Tauri 命令/事件与界面状态
│   ├── src/collection/         # OpenCollection 加载、模型与原子保存
│   ├── src/draft.rs            # 变量草稿、JSONC、请求体
│   ├── src/execution.rs        # 请求执行链与子请求
│   ├── src/http.rs             # HTTP/Cookie/重定向/代理
│   ├── src/script.rs           # QuickJS 脚本与 bru/req/res
│   ├── src/scheduler.rs        # 并发、排队、取消
│   ├── src/private.rs          # 私有值与 Keychain
│   ├── capabilities/           # 窗口能力配置
│   ├── tauri.conf.json         # 开发、窗口及打包配置
│   ├── Cargo.toml
│   └── Cargo.lock
├── AGENTS.md                   # 编码 agent 入口
├── CLAUDE.md                   # Claude Code 入口
├── LESSONS.md                  # 错题本
├── examples/                   # 演示集合与本地服务
├── docs/                       # 设计、维护流程、规范与 ADR
├── rust-toolchain.toml
├── vite.config.ts
├── package.json
└── pnpm-lock.yaml
```

项目是独立 Git 仓库（`git@github.com:WongGaoZh/trove.git`），不再使用工作区根目录的 Git。构建产物、依赖和本地 IDE 文件不进入版本控制，两个依赖锁文件应保留。

## 维护与反馈

需求只从 GitHub issue 进入：<https://github.com/WongGaoZh/trove/issues>。新 issue 会按[维护流程](docs/maintenance.md)分诊、复现、修复和回复；修复发版后请报告者确认再关闭。

- 编码 agent 入口：[AGENTS.md](AGENTS.md)；Claude Code 读 [CLAUDE.md](CLAUDE.md)。
- [架构问题与重构路线](docs/refactoring-roadmap.md)记录风险优先级、源码依据和五个阶段的验收条件。
- 已返工过的错误：[LESSONS.md](LESSONS.md)。
- 写代码与验收：[代码规范](docs/code-standards.md)。
- 循环任务提示词：[docs/loops.md](docs/loops.md)。

第一次启用前，在仓库上创建四个状态标签，命令见[维护流程](docs/maintenance.md#第一次启用)。

## 模板来源与设计

初始化命令：

```sh
pnpm dlx create-tauri-app@4.7.5 rust-api-client --template vue-ts --manager pnpm --identifier dev.local.rustapiclient --tauri-version 2 --yes
```

该命令用于在新目录复现模板；当前项目已生成，后续直接使用启动与构建命令。

- [Tauri 官方项目创建文档](https://v2.tauri.app/start/create-project/)
- [首版设计](docs/specification.md)
- [设计讨论](docs/design.md)
- [领域术语](GLOSSARY.md)
