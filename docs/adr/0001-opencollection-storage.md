# 采用 OpenCollection YAML 作为集合存储格式

用户希望通过开发 Rust/Tauri API 桌面工具学习并用于日常工作，已有采用 `info`、`http`、`settings` 结构的 YAML 请求。决定采用 OpenCollection YAML，替代自定义 JSON 方案，以复用既有文件结构，并方便编辑多行请求体、脚本和查看 Git 差异。

这一选择引入了遵循外部规范及管理版本兼容性的成本。首版具体支持范围需要明确；采用集合文件规范与兼容 Bruno 脚本 API 是独立决策，不能以文件可解析代替执行行为的兼容验证。
