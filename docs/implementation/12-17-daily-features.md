# 阶段 12–17：日常功能实现状态

## 已完成

- **12 请求体**：form-urlencoded、multipart 文本/文件、file body；上传文件使用流式 `ReaderStream` / `reqwest::Part::file`；界面支持 JSON 结构编辑。
- **13 Cookie 与重定向**：reqwest cookie store 按执行器（集合+环境）隔离；手动重定向最多 5 次，同源保留认证，跨源剥离 Authorization/Cookie/Proxy-Authorization，`forwardAuthorizationHeader` 只放行 Authorization；本地服务断言实际 Header。
- **14 代理与 TLS**：集合代理配置、HTTP/HTTPS 代理、认证、bypass、私有 CA 文件；系统代理继承读取操作系统与 HTTP_PROXY/HTTPS_PROXY/NO_PROXY，未配置时直连；mTLS 返回明确未支持提示。
- **15 持久化与秘密**：非秘密私有值写应用数据目录；`secret: true` 变量写 macOS Keychain（`security` CLI）；日志、错误与响应凭证 Header 遮蔽；界面“保存环境”按钮；编辑环境时可显式清除已保存秘密，变量取消 `secret` 标记会清理旧账户。
- **16 YAML 编辑**：请求 YAML 源码查看、保存前解析校验、同目录临时文件 + rename 原子替换、加载时哈希冲突检测；保存后通过 `refresh_request` 刷新请求视图且保留调度器/会话/取消令牌。
- **06 脚本兼容**：`console.debug`、`req.headerList` 的 `key/name/value`、`req.getHeaders()` 对象视图、`bru.getEnvName()` 已补齐，真实 Bruno 集合前置脚本可执行。
- **17 响应边界**：HTTP 正文 64 MiB 上限、脚本正文 16 MiB 上限、界面预览 2 MiB 截断标记；响应脚本按需读取正文，未读取正文的脚本不会因大响应 OOM。

## 已知未完成

- 15：真实 Keychain 的人工验证。
- 16：表单字段保存到请求 YAML 已完成（见 [22 请求表单保存闭环](22-request-form-save.md)）；CodeMirror 6 按需加载、冲突时双份内容保留仍未完成。
- 17：响应临时文件、脚本读取未完成正文的显式标记、流式下载。

## 响应另存

界面预览最多 2 MiB。完整接收的响应按随机 ID 保存在进程内的脱敏字节缓存，按插入顺序淘汰，最多 100 MiB、256 条。另存通过 `write_response_file` 写出，不重新请求。达到 HTTP 64 MiB 读取上限而被截断的响应不支持完整下载。缓存淘汰或重启后，大响应需重新发送，历史预览不会伪装成完整文件。没有下载 ID 的完整文本快照仍支持另存文本。

## 验证

```sh
cd /path/to/trove
cargo test --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
pnpm typecheck
pnpm test
pnpm build
```

Rust 共 86 个测试通过；前端 3 个 Vitest 测试通过。详细覆盖见各 `tests/` 文件。
