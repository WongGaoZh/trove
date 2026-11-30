# 阶段 07：子请求 runRequest 与自动登录闭环

运行验证：

```sh
cd /path/to/trove
cargo test --manifest-path src-tauri/Cargo.toml --test execution
```

## 调用入口

- `execution::Executor::new(collection, environment, script_options)`：构建连接池、Tokio 运行时与执行器。
- `Executor::execute(request_id, variables)`：执行顶层请求并返回响应、日志和最终变量。
- `script::ScriptHost`：脚本到执行器的宿主桥接，提供 `bru.runRequest`、`req` 与 `res`。
- `Executor` 内部维护调用链栈、循环检测与 8 层嵌套上限。

## 已实现的行为

- `await bru.runRequest(path)` 执行完整子请求：集合脚本 → 请求脚本 → 变量解析/认证 → HTTP → 请求响应脚本 → 集合响应脚本。
- 子请求与父请求各用独立 QuickJS 运行时；环境会话/私有变量通过 Rust 上下文共享，子请求结束前合并回父上下文。
- 父脚本恢复后能读到子请求响应脚本写入的 Token；父请求在 before 脚本之后才解析最终变量与认证 Header。
- `res.getStatus/getHeaders/getHeader/getBody/getText` 可用；`getBody()` 按 JSON 响应解析，否则返回文本。
- `req.getUrl/getHeaders/getHeader/setHeader/headerList.each` 可用；`setHeader` 修改发送前草稿。
- `bru.getRequestPath()` 返回当前请求标识，登录请求据此跳过自动登录分支。
- 循环引用报出完整链路；嵌套超过 8 层报错；`Promise.all` 并列子请求立即报错；忙循环在子请求完成后仍被预算中断。
- 前置脚本失败不发送请求；响应脚本失败返回 `AfterScript`，保留已收到的响应与日志。
- 本地测试服务断言自动登录后业务请求实际携带 `Authorization: Bearer fresh-token` 与脚本设置的 Header。

## 当前实现边界

- 宿主子请求在脚本线程同步执行，完成后解析 Promise；因此没有“脚本返回时仍有未完成宿主调用”的情况。取消、取消后的环境写入拦截与顶层排队在 08 统一实现。
- 每次脚本执行创建独立 OS 线程；全局最多两个活跃脚本工作线程在 08 通过调度器实现。
- 顶层执行是阻塞调用，界面桥接必须放到专用阻塞线程，不能直接在 Tokio 运行时线程调用。

## 涉及的 Rust 概念

- `Arc<dyn ScriptHost>` 对象安全 trait，把脚本线程与执行器解耦。
- `Arc<Mutex<VariableContext>>` 跨父子请求共享环境，锁内只做短读写。
- 调用链 `Arc<Mutex<ChainState>>` 与 `Drop` guard 保证异常路径出栈；致命循环/深度错误单独保存，避免嵌套错误消息被截断。
- 递归执行与所有权：`Request` 克隆后跨递归，`Executor` 用 `Arc` 克隆。
- `tokio::runtime::Runtime::block_on` 在脚本线程驱动异步 HTTP；脚本引擎在 Promise 完成后继续。
