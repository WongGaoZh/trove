# 阶段 05：HTTP 执行器与本地测试服务

运行验证：

```sh
cd /path/to/trove
cargo test --manifest-path src-tauri/Cargo.toml --test http_executor
```

测试使用进程内 Hyper 回显服务，验证客户端实际发出的内容，不依赖公网。

## 调用入口

- `http::HttpClient::new`：构建复用连接池的异步客户端；暂时禁用代理与自动重定向。
- `http::HttpClient::execute(&ResolvedRequest, HttpOptions)`：发送请求并返回状态、响应 Header、正文与耗时。
- `http::HttpOptions::from_settings`：请求设置 → 集合 `http.timeout` → 默认 30 秒；`timeout: 0` 表示不设总超时。
- `http::HttpResponse::header`：大小写不敏感的响应 Header 查询。

## 已实现的行为

- GET、POST、PUT、PATCH、DELETE、OPTIONS、HEAD 等常用方法；HEAD 响应正文为空。
- Query 参数保留顺序与重复值；只在组件边界编码；已有 `%HH` 不重复编码；URL 路径中的 `%20` 保留。
- Header 保留重复项、空值与顺序；非法 Header 名/值返回明确错误。
- JSON 正文自动补 `application/json`，文本正文补 `text/plain; charset=utf-8`；显式 Content-Type 不被覆盖。
- Bruno 允许只写 `type: multipart-form` 的空 multipart 正文。Trove 将其解析为空 parts，保留原 YAML，并继续支持带 `data` 的文本和文件 parts。
- 超时覆盖发送与正文读取；`timeout: 0` 可等待慢响应；连接失败与超时分类为不同错误。
- 非 2xx 作为正常响应返回；非法 URL、方法、Header 返回明确错误。
- 本阶段不跟随重定向（3xx 原样返回），不管理 Cookie，不使用代理；这些在 13、14 实现。

## 涉及的 Rust 概念

- `async`/`await` 与 Tokio 测试运行时；每连接一个任务。
- `reqwest::Client` 连接池复用；`RequestBuilder` 配置超时与 Header。
- `url::Url` 组件解析、`HeaderMap` 多值追加、`HeaderName`/`HeaderValue` 校验。
- `Duration`/`Instant` 计时；错误分类基于 `reqwest::Error` 的 `is_timeout`/`is_connect`。
