# MCP 发现与调试

[设计与权限](../design-mcp.md) · [stdio 回归测试](../../src-tauri/tests/mcp.rs)

## 查找请求

先用 `trove.list_workspaces` 获取工作区名称，再用 `trove.resolve_workspace` 查询单个工作区的权限。共享权限每次调用重新加载。手动别名保留完整权限。

`trove.search_requests` 支持省略 collection。query 按空白分词，每个词都要命中名称、路径或脱敏后的 URL，不区分大小写。method 精确匹配，folder 使用目录前缀。结果按工作区集合顺序和请求路径排列。

```json
{"workspace":"demo","query":"orders","method":"GET","fields":["collection","path","name"],"limit":10,"offset":0}
```

默认 25 条，最多 100 条。下一页传入 next_offset，值为 null 表示结束。额外可选字段有 method、url 和 status。`trove.list_requests` 要求 collection，未指定 limit 和 offset 时保留旧版全量列表。用 `trove.validate_collection` 获取完整的文件、字段、原因、修复建议和被阻塞请求列表。

## 预览与执行

`trove.get_effective_config` 返回继承的认证类型、合并的 Header 以及集合、文件夹和请求脚本。脚本所在文件夹按从外到内的顺序列在 `scripts.folders`，每项包含集合相对路径 `path` 和脱敏后的 `scripts`。`trove.get_request` 仍只列出请求自身的脚本。`trove.preview_request` 和 `trove.run_request` 可使用同一份参数。

```json
{
  "workspace":"demo","collection":"orders","request":"create","environment":"local",
  "overrides":{
    "headers":{"X-Test":"demo"},
    "query":{"page":"2"},
    "body":{"type":"json","data":"{\"quantity\":2}"}
  }
}
```

预览只做静态解析，单独返回 query。脚本生成的变量尚不可用。临时参数使用字面值，Header 按大小写不敏感的名称替换，Query 按原名替换。Body 支持 json、text 字符串及 form-urlencoded 的 name/value 数组。不接受文件路径、URL 替换或脚本覆盖。执行会触发原有脚本及网络请求，使用本地测试服务验证。

## 调试记录

执行返回 run_id。传 workspace、collection 给 `trove.get_request_history` 获取摘要，可加 request 筛选，或用 run_id 获取单条快照。`trove.get_timeline` 默认取最近一次匹配记录，按发送顺序列出子请求和主请求。发送前失败时步骤可能为空。失败快照的 execution_error 记录脱敏错误。

`trove.compare_responses` 接受 workspace、collection、before 和 after，后两个字段是 run_id。对比状态、响应头和可解析的 JSON 或文本，返回 JSON Pointer 路径和两次耗时，最多展示 100 处差异。无正文或已截断时拒绝对比。

历史按工作区别名、根目录和集合隔离，全部工具重新验证执行权限。当前进程最多保留 50 条、合计约 8 MiB，单条快照超过 1 MiB 仅保留摘要与时间线。重启清空，不加载桌面历史。

## 构建识别

设置页展示内置与安装命令的 SHA-256 前十位，比较时使用完整值。即使版本相同，文件不同也会提示重新安装。已启动的 stdio 进程要重启才会加载新命令。
