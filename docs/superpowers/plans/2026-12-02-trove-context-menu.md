# Trove Context Menu P0-P3 Implementation Plan

> **For agentic workers:** Implement the tasks in order by phase, keeping each phase independently testable.

**Goal:** Add a safe, native-feeling context menu to Trove and progressively support P0 actions, creation, mutation, and selected optional P3 utilities without rewriting unrelated collection files.

**Architecture:** Keep menu state and shell-safe formatting in small TypeScript helpers. Put all filesystem mutations behind Rust bridge commands that validate collection-relative paths, use create-new/atomic writes, and return a refreshed collection view. Reload replaces one loaded collection snapshot while sharing scheduler, execution, and private-store state so open tabs and running requests survive a refresh.

**Tech Stack:** Vue 3 + TypeScript + Vitest, Tauri 2 bridge, Rust 2024, OpenCollection YAML, macOS Finder/Terminal integration.

**Spec:** `docs/implementation/20-bruno-layout.md` and the P0-P3 handoff in `/var/folders/86/r16k4gss7q777630vdx83v7r0000gn/T/trove-right-click-handoff-2026-12-02.md`.

## Global Constraints

- Collection files are user files: only explicit edits are written, atomically, while preserving unrelated YAML fields and formatting.
- Relative paths reject absolute paths, `..`, `.`, empty segments, NUL bytes, and path escapes.
- Running requests cannot be closed, renamed, cloned over, or deleted; folders containing running tabs cannot be deleted.
- Context menus attach to tree rows and tabs; text inputs retain the system context menu.
- Existing uncommitted changes remain intact and are not reverted or committed.
- Before completion run the repository commands in `docs/code-standards.md`; report the known intermittent scheduler test separately if it recurs.

## Review Focus

- A malicious or malformed relative path must never escape the collection root (Rust mutation tests).
- A duplicate name must fail without changing existing files (creation/clone/rename tests).
- A rename must update `info.name` while preserving unrelated YAML text through the Document API (frontend helper test plus mutation integration test).
- Reload must preserve scheduler/execution handles and open tab state (bridge reload test and frontend tab coordination tests).
- Menu actions must not intercept input-field right clicks and must disable destructive actions while a request is running (frontend tests/inspection).

### Task 1: Safe collection mutation and reload bridge

**Files:**
- Create: `src-tauri/src/collection/mutate.rs`
- Modify: `src-tauri/src/collection/mod.rs`, `src-tauri/src/bridge.rs`, `src-tauri/src/lib.rs`
- Test: `src-tauri/tests/collection_mutations.rs`

- [ ] Write failing tests for path validation, create request/folder, clone/rename, duplicate rejection, trash/delete, and reload snapshot replacement.
- [ ] Implement validated relative path/name helpers and atomic create/rename/clone operations.
- [ ] Implement `create_request`, `create_folder`, `clone_request`, `rename_request`, `delete_item`, `reload_collection`, and `open_terminal` bridge commands.
- [ ] Preserve shared schedulers/executions/private store when replacing one loaded collection.
- [ ] Run focused Rust tests, then the full Rust suite.

### Task 2: P0-P2 context menu and UI flows

**Files:**
- Create: `src/lib/contextMenu.ts` and tests if pure menu logic is extracted.
- Modify: `src/App.vue`

- [ ] Add failing tests for menu item availability, tab closing coordination, and folder running-state protection.
- [ ] Add tree, tab, and request-toolbar context menus with P0 actions: send, reveal, copy path, info, Settings, refresh, and close.
- [ ] Add create request/folder dialogs wired to bridge commands and collection snapshot refresh.
- [ ] Add clone, rename, and confirmed trash deletion with YAML `info.name` updates and affected-tab coordination.
- [ ] Keep input context menus untouched and add disabled states for running requests/folders.
- [ ] Run Vitest and typecheck.

### Task 3: Selected P3 utilities

**Files:**
- Create: `src/lib/curl.ts`, `src/lib/curl.test.ts`
- Modify: `src/App.vue` (integration only)

- [ ] Write failing cURL quoting tests.
- [ ] Implement cURL generation for enabled headers and supported request bodies, then expose Copy as cURL in request menus.
- [ ] Add Open in Terminal and folder batch dispatch using the bridge/send path; file watching remains optional if it cannot be added without destabilizing reload state.
- [ ] Run focused and full frontend tests.

### Task 4: Documentation and verification

- [ ] Update the relevant implementation document with observable menu behavior, bridge contracts, and known unverified UI steps.
- [ ] Run `pnpm typecheck`, `pnpm test`, `pnpm build`, Rust test/fmt/clippy commands, and `pnpm tauri build --bundles app` where the local toolchain permits.
- [ ] Inspect `git diff` to ensure no unrelated existing changes were reverted or included in a commit.
