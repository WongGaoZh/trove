# Bruno P0/P1 implementation handoff

- Bruno checkout: `/Users/ssa-user/work/workspace/home-workspace/home-workspace/bruno`, HEAD `1865ef9`.
- Actual Trove repo: `/Users/ssa-user/work/workspace/home-workspace/rust-api-client`; the nested `home-workspace/home-workspace/rust-api-client` directory only contains docs and is not the active source checkout.
- Existing Trove worktree is intentionally dirty with prior user work. Preserve it; do not reset or commit/push.
- Trove already has request form save/dirty/⌘S, request/collection/folder config editors, environment CRUD, tab restore, right-click menus, create/clone/rename/trash, folder batch dispatch, and basic cURL paste create.
- Bruno evidence: `packages/bruno-app/src/components/Sidebar/NewRequest/index.js` (request types and cURL), `.../CollectionItemRow/index.jsx` (context menu copy/paste/run/generate code/example), `packages/bruno-app/src/utils/curl/parse-curl.js` (rich cURL flags), `packages/bruno-app/src/utils/importers/` and `src/utils/exporters/` (multi-format import/export), `packages/bruno-electron/src/ipc/collection.js` (filesystem operations), `.../RunCollectionItem/` (runner).
- P0 implementation target: richer cURL flags, new-request type/cURL path, tree copy/paste, collection Run entry.
- P1 implementation target: runner options, cURL/raw HTTP code generation, Postman v2 JSON import/export and safe new-collection bridge.
- P2/P3 deferred: GraphQL/gRPC/WebSocket execution, API Specs/OpenAPI sync, Mock Server, Examples, Git, full format matrix, full codegen language matrix, Assert/Tests summary.
- User explicitly requested context compression before code. The comparison report and plan are saved in `docs/implementation/24-bruno-capability-gap.md` and `docs/superpowers/plans/2026-12-02-bruno-p0-p1.md`; use those as the compact source of truth.
