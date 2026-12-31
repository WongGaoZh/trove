# 阶段 06：QuickJS 脚本运行时与 bru 变量 API

运行验证：

```sh
cd /path/to/trove
cargo test --manifest-path src-tauri/Cargo.toml --test script_runtime
```

## 调用入口

- `script::run_phase(collection_scripts, request_scripts, phase, variables, options)`：执行一阶段脚本并返回更新后的变量与日志。
- `ScriptOptions`：默认 5 秒预算、32 MiB 堆限制；测试可缩短预算或降低限制。
- `ScriptFailure`：阶段、来源（集合/文件夹/请求）、序号、错误类别、消息、堆栈与失败前的变量/日志。

## 已实现的行为

- 每个脚本在独立线程和独立 QuickJS `Runtime`/`Context` 中执行；脚本之间不共享顶层 `let/const`。
- 执行器按[脚本顺序](../specification.md)加载请求所在路径的脚本。响应阶段调用 req.setHeader 无法改变已发送的请求。
- 提供 `bru.getEnvVar/setEnvVar/getVar/setVar/deleteVar/interpolate` 与 `console.log/info/warn/error`；变量值以字符串进入脚本 API。
- `bru.deleteVar(name)` 只删除当前 `VariableContext.request_temp` 条目，不删除其他变量层。
- `req.headerList.upsert(name, value)` 经 `ScriptHost` 更新请求草稿；Header 名大小写不敏感，成功后刷新当前脚本的 Header 快照，因此 `getHeader`、`getHeaders`、`headerList.each` 和后续脚本都能读到新值。`req.setHeader` 使用同一更新路径。
- `req.getUrl/getHeaders/getHeader/setHeader/headerList.each/upsert` 与 `res.getStatus/getHeaders/getHeader/getBody/getText` 由脚本前导代码映射到 `ScriptHost`；独立运行时没有对应宿主能力时，写 Header 或运行子请求会返回明确错误。
- QuickJS 将每段脚本包在 async 函数中；本地假响应测试覆盖 Portal 所用的 `await bru.runRequest`、可选链、模板字符串、正则、`Date.now()`、`for...of`、`filter/includes` 和 `try/finally`，不触网、不读取环境配置或真实凭证。
- 日志记录级别、消息与时间戳；脚本异常保留消息与堆栈，后续脚本停止。
- 5 秒预算由看门狗线程设置原子中断标记，QuickJS 中断处理器读取该标记；无限循环不可被脚本捕获后继续。
- 32 MiB 堆限制由 QuickJS 运行时执行；超限映射为内存错误。
- 超时后脚本不再执行后续写入；已完成的变量写入保留，未执行到的写入不会发生。
- 不同请求使用不同 `VariableContext`，请求临时变量互不污染。

## 本阶段边界

- `bru.runRequest` 的执行链、父子请求隔离与请求级 `ScriptHost` 集成见 07；脚本 API 返回 Promise，宿主子请求当前在脚本线程内同步完成后再交给 Promise。
- 全局最多两个活跃脚本工作线程、排队与取消确认在 08 实现。

## 涉及的 Rust 概念

- 线程隔离：`std::thread::spawn` + `JoinHandle`，QuickJS 运行时在脚本线程内创建。
- 共享状态：`Arc<Mutex<VariableContext>>`，宿主函数只在调用期间短暂加锁。
- 原子取消：`Arc<AtomicBool>` 由看门狗置位，`Runtime::set_interrupt_handler` 读取。
- FFI 生命周期：`Runtime`/`Context` 在 `context.with` 闭包内使用，异常通过 `catch` 提取消息与堆栈。
- `rquickjs` 的 `Function::new` 把 Rust 闭包注册为全局宿主函数；JS 前导脚本构建 `bru` 与 `console`。
