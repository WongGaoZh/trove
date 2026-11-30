# 阶段 06：QuickJS 脚本运行时与 bru 变量 API

运行验证：

```sh
cd /path/to/trove
cargo test --manifest-path src-tauri/Cargo.toml --test script_runtime
```

## 调用入口

- `script::run_phase(collection_scripts, request_scripts, phase, variables, options)`：执行一阶段脚本并返回更新后的变量与日志。
- `ScriptOptions`：默认 5 秒预算、32 MiB 堆限制；测试可缩短预算或降低限制。
- `ScriptFailure`：阶段、来源（集合/请求）、序号、错误类别、消息、堆栈与失败前的变量/日志。

## 已实现的行为

- 每个脚本在独立线程和独立 QuickJS `Runtime`/`Context` 中执行；脚本之间不共享顶层 `let/const`。
- 前置顺序：集合前置 → 请求前置；响应顺序：请求响应 → 集合响应。
- 提供 `bru.getEnvVar/setEnvVar/getVar/setVar/interpolate` 与 `console.log/info/warn/error`；变量值以字符串进入脚本 API。
- 日志记录级别、消息与时间戳；脚本异常保留消息与堆栈，后续脚本停止。
- 5 秒预算由看门狗线程设置原子中断标记，QuickJS 中断处理器读取该标记；无限循环不可被脚本捕获后继续。
- 32 MiB 堆限制由 QuickJS 运行时执行；超限映射为内存错误。
- 超时后脚本不再执行后续写入；已完成的变量写入保留，未执行到的写入不会发生。
- 不同请求使用不同 `VariableContext`，请求临时变量互不污染。

## 本阶段边界

- 本阶段脚本是同步执行模型；`bru.runRequest`、父子请求独立运行时、异步宿主调用与真正的 Promise 等待在 07 实现。
- 全局最多两个活跃脚本工作线程、排队与取消确认在 08 实现。
- `req`/`res` 对象随 HTTP 执行链在 07/11 补齐。

## 涉及的 Rust 概念

- 线程隔离：`std::thread::spawn` + `JoinHandle`，QuickJS 运行时在脚本线程内创建。
- 共享状态：`Arc<Mutex<VariableContext>>`，宿主函数只在调用期间短暂加锁。
- 原子取消：`Arc<AtomicBool>` 由看门狗置位，`Runtime::set_interrupt_handler` 读取。
- FFI 生命周期：`Runtime`/`Context` 在 `context.with` 闭包内使用，异常通过 `catch` 提取消息与堆栈。
- `rquickjs` 的 `Function::new` 把 Rust 闭包注册为全局宿主函数；JS 前导脚本构建 `bru` 与 `console`。
