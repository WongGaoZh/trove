# Postman Native Git v3 导入 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 让 Trove 能选择一个 Postman Native Git v3 集合目录，读取 `definition.yaml`、`*.request.yaml` 和关联环境文件，并在不修改原目录的前提下导入为新的 OpenCollection 集合。

**Architecture:** 增加一个纯 TypeScript Native Git v3 适配器，把 Postman v3 YAML 文件集合转换成现有的 bundled OpenCollection 文档；复用已有的 Rust `create_collection_from_source` 物化为目录式集合。Tauri 只负责在用户选择的目录内安全收集 YAML 文件，Vue 负责目录选择、预览警告和确认导入，原始 Postman 目录保持只读。

**Tech Stack:** Vue 3 + TypeScript + `yaml`、Tauri 2、Rust `serde_yaml_ng`、Vitest、Rust integration tests。

**Spec:** `docs/specification.md`、`docs/adr/0001-opencollection-storage.md`、`docs/implementation/24-bruno-capability-gap.md`

## Global Constraints

- 继续使用现有 OpenCollection 1.0.0 和 `create_collection_from_source` 物化流程，不改变 Trove 的源文件格式。
- 原 Postman 目录只读；导入只在用户确认后创建新集合，目标目录已存在时失败。
- 请求、环境变量、脚本和错误信息不得写日志或回显凭证值；秘密变量只保留 `secret` 标记，实际值交给 Trove 私有值机制。
- 单元测试不触网、不读取真实用户目录；使用脱敏后的真实 Postman Native Git v3 字节夹具。
- Native v3 的 `pm.*` 脚本不做通用语义翻译；保留可映射脚本并对未转换/不支持能力给出明确提示。

## Review Focus

- 同一字段既可能是映射也可能是数组：请求 `headers`、`queryParams`、认证凭据；测试两种形状并验证结果一致。
- 文件路径和集合名称含空格、中文、重复名称或 `..`：必须得到安全且可物化的 OpenCollection 路径，不允许目录逃逸。
- `$kind: collection`、文件夹 `definition.yaml`、请求文件和 `.resources/examples` 混在一起：只读取应执行的文件，跳过示例并说明原因。
- 环境变量包含 `secret`、`disabled`、空值或普通值：转换后不泄露秘密，保留状态和变量名。
- Postman 脚本类型、请求体类型或认证类型未支持：不静默丢失，导入结果带路径级警告。

### Task 1: Native Git v3 纯转换器

**Files:**
- Create: `src/lib/postmanNativeGit.ts`
- Create: `src/lib/postmanNativeGit.test.ts`
- Create: `fixtures/postman-native-v3/collection/.resources/definition.yaml`
- Create: `fixtures/postman-native-v3/collection/CM/.resources/definition.yaml`
- Create: `fixtures/postman-native-v3/collection/CM/测试请求.request.yaml`
- Create: `fixtures/postman-native-v3/environments/02-dev.environment.yaml`
- Modify: `src/lib/postmanDocument.ts` only when shared OpenCollection/Postman types need to be exported or extended

**Interfaces:**
- Consumes: `PostmanNativeFile { relativePath: string; source: string }` and a collection file set plus optional environment file set.
- Produces: `convertPostmanNativeGitV3(input): { document: OpenCollectionDocument; warnings: string[] }`.

- [x] **Step 1: Write the failing tests** for collection metadata, nested folder/request conversion, map/array headers and query parameters, JSON/text bodies, bearer/basic/noauth auth, environment conversion, secret/disabled variables, skipped examples, and unsupported-field warnings.
- [x] **Step 2: Run `pnpm vitest run src/lib/postmanNativeGit.test.ts` and confirm the new tests fail because the adapter does not exist.**
- [x] **Step 3: Implement the adapter** using `yaml.parse` and existing Postman/OpenCollection conversion types. Use directory-relative paths for ordering and names, map collection/folder scripts only for `http:beforeRequest` / `http:afterResponse`, preserve code without evaluating it, and warn on `pm.*`/unsupported script semantics.
- [x] **Step 4: Run the focused tests and verify they pass.**
- [x] **Step 5: Run `pnpm test` to catch regressions in the existing Postman JSON converter.**

### Task 2: Safe Tauri directory reader

**Files:**
- Create: `src-tauri/src/postman_native.rs`
- Create: `src-tauri/tests/postman_native.rs`
- Modify: `src-tauri/src/bridge.rs`
- Modify: `src-tauri/src/lib.rs`

**Interfaces:**
- Consumes: an absolute directory selected by the user.
- Produces: `PostmanNativeSourceView { files: Vec<PostmanNativeFileView>, environments: Vec<PostmanNativeFileView> }` through `read_postman_native_git_source`.

- [x] **Step 1: Write failing Rust tests** for accepting a collection directory with root `definition.yaml`, collecting only YAML source files, finding an adjacent Postman `environments` directory, rejecting a non-collection directory, and rejecting symlink/path traversal outside the selected root.
- [x] **Step 2: Run `cargo test --manifest-path src-tauri/Cargo.toml postman_native` and verify the tests fail for the missing reader/command.**
- [x] **Step 3: Implement bounded recursive collection using canonical paths and relative-path validation.** Skip `.git`, hidden directories, `.resources/examples`, non-YAML files, and unrelated Postman metadata; never print file contents.
- [x] **Step 4: Register the command, run the focused Rust tests, and verify the result contains the fixture files in deterministic order.**

### Task 3: Collection-menu import flow

**Files:**
- Modify: `src/lib/contextMenu.ts`
- Modify: `src/lib/contextMenu.test.ts`
- Modify: `src/App.vue`

**Interfaces:**
- Consumes: `read_postman_native_git_source`, `convertPostmanNativeGitV3`, and the existing `import_postman_collection` bridge.
- Produces: a collection context-menu item `导入 Postman Git v3…`, a directory chooser, confirmation dialog, warning display, and post-import reload/selection.

- [x] **Step 1: Write the failing menu test** asserting the collection menu exposes the new Native Git v3 import action while retaining JSON import/export.
- [x] **Step 2: Run the focused Vitest test and verify it fails before the menu/action is added.**
- [x] **Step 3: Implement directory selection and reuse the existing import confirmation state.** Require the selected directory to be a Postman collection root, show the derived name/target/warnings, and call the existing safe materialization bridge only after confirmation.
- [x] **Step 4: Run focused frontend tests and `pnpm typecheck`.**
- [x] **Step 5: Manually verify the real Trove window can select a sanitized fixture, cancel without writing, confirm into a new collection, and load the imported request/environment.** Record any UI-only verification limitation rather than claiming automation.

### Task 4: Documentation and full verification

**Files:**
- Create: `docs/implementation/25-postman-native-git-v3.md`
- Modify: `README.md`

- [x] **Step 1: Document supported Native Git v3 layout, import scope, environment handling, unsupported script semantics, and the fact that the source directory is never rewritten.**
- [x] **Step 2: Run the complete project verification in the project-defined order:** `pnpm typecheck`, `pnpm test`, `pnpm build`, `cargo test --manifest-path src-tauri/Cargo.toml`, `cargo fmt --manifest-path src-tauri/Cargo.toml -- --check`, `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`, and `pnpm tauri build --bundles app`.
- [x] **Step 3: Review `git diff` and `git status` to confirm only this feature's files changed on top of the user's existing worktree changes.**
- [x] **Step 4: Report exact verification results, including any manual UI step not covered by automation.**
