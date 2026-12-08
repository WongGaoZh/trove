# URL 输入框粘贴 cURL 设计

## 意图

让 Trove 的请求创建入口接近 Postman：用户可以在 URL 输入框直接粘贴常见 cURL 命令，Trove 解析出方法、URL、请求头和请求体，先展示可确认的创建预览，再在当前集合/文件夹中新建请求文件。普通 URL 粘贴继续保持原有编辑行为。

## 交互

1. 用户在当前请求的 URL 输入框粘贴以 `curl` 开头的文本。
2. Trove 阻止原始文本写入 URL，解析 cURL 并打开“从 cURL 创建请求”确认面板。
3. 面板显示请求名称、方法、URL、请求头数量和正文预览；用户可以修改名称后确认或取消。
4. 确认后复用现有 `create_request` 命令写入当前请求所在文件夹，刷新集合并打开新请求页签。
5. 解析失败时不写用户文件，保留当前请求内容并显示具体错误。

## 解析范围

支持常见 POSIX shell 写法：`curl` 命令、单/双引号、反斜杠换行、`-X/--request`、`--url`、位置 URL、重复 `-H/--header`、`-d/--data`、`--data-raw`、`--data-binary`。`-G/--get` 将请求方法设为 GET。`--compressed`、`--insecure`、`--location` 等传输选项安全忽略并记录 warning。未知的会改变请求语义的选项返回可读错误。

请求体按 `Content-Type` 推断 OpenCollection body 类型：JSON 使用 `json`，其他正文使用 `text`。请求头保持顺序和重复项；变量解析、multipart、文件上传、认证选项和 shell 命令替换不在本次范围内。

## 约束

- 解析器是无副作用的纯 TypeScript 函数，不能访问文件系统或网络。
- 创建继续使用现有 `create_request`，只在用户确认后写文件；新文件使用 `info.type: http`。
- 当前请求不会被覆盖；创建失败时不关闭当前页签。
- 解析器错误和 warning 不进入用户集合文件。
- 输入框仍保留普通文本的系统粘贴行为。

## 验收

- 纯函数测试覆盖方法/URL、headers、JSON/text body、引号和换行、`-G`、未知选项与无 URL 错误。
- 前端 typecheck/test/build 通过。
- 手工验证：在真实窗口的 URL 输入框分别粘贴 GET/POST cURL，确认预览、取消、创建后新页签和原请求保持不变。
