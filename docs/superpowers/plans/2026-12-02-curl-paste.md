# cURL Paste Import Implementation Plan

> **For agentic workers:** Implement the tasks in order by phase, keeping each phase independently testable.

**Goal:** Parse common cURL commands pasted into Trove's URL input and create a confirmed OpenCollection request while preserving the existing request editor flow.

**Architecture:** A pure TypeScript parser returns a normalized cURL request and warnings. App.vue detects cURL paste, opens a confirmation modal, serializes the normalized request into a new request YAML source, and calls the existing `create_request` command. No Rust command or dependency is needed.

**Tech Stack:** Vue 3, TypeScript, Vitest, existing `yaml` package, Tauri `invoke` bridge.

**Spec:** `docs/superpowers/specs/2026-12-02-curl-paste-design.md`.

## Global Constraints

- Normal URL paste keeps its current behavior.
- cURL parsing has no filesystem, network, or shell side effects.
- The current request is never overwritten; file creation happens only after confirmation.
- Existing uncommitted changes remain untouched.

## Review Focus

- Shell quotes and backslash continuations must produce the same argument values users pasted (parser tests).
- Repeated headers and body flags must preserve order and use the last body flag consistently (parser tests).
- Unknown semantic flags must fail with a useful message while harmless transport flags become warnings (parser tests).
- A failed parse or create command must leave the active tab and user files unchanged (frontend flow inspection).
- Imported JSON body type must match the content type without exposing a shell command or executing substitution (parser/source tests).

### Task 1: Pure cURL parser

**Files:**
- Create: `src/lib/curlImport.ts`
- Test: `src/lib/curlImport.test.ts`

- [x] Write failing tests for tokenization, method/URL, headers, body flags, JSON/text inference, `-G`, warnings, and errors.
- [x] Implement `parseCurlCommand(source: string): CurlImportResult` with no side effects.
- [x] Run focused tests and the full Vitest suite.

### Task 2: Confirmed import flow and Postman-like input affordance

**Files:**
- Modify: `src/App.vue`

- [x] Add failing component-level or pure flow tests where practical; keep parser behavior covered in Task 1.
- [x] Detect cURL text in the URL input paste event without changing ordinary URL paste.
- [x] Add a confirmation modal with editable request name, method/URL summary, headers/body summary, warnings, and cancel/create actions.
- [x] Generate a new request YAML source and call `create_request` with the active collection/folder; refresh and open the returned tab.
- [x] Add a visible hint/affordance near the URL input that accepts URL or cURL paste, matching the existing Trove visual language.
- [x] Run typecheck, Vitest, and Vite build.

### Task 3: Documentation and full verification

- [x] Update `docs/implementation/21-context-menu.md` or add a focused implementation note describing cURL paste behavior and supported flags.
- [ ] Run the final `pnpm tauri build --bundles app` and the complete repository verification loop.
- [ ] Restart the rebuilt `Trove.app`; report the manual URL-paste checks separately from automated verification.
