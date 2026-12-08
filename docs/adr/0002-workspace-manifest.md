# 使用根目录 workspace.yml 持久化 Trove Workspace

Trove 将 Workspace 作为独立于 Collection 的容器，采用根目录 `workspace.yml` 记录 Workspace 名称、类型和 Collection 成员；每个 Collection 继续在自己的目录中保存 `opencollection.yml`。选择这个方案是为了与 Bruno 的可版本控制目录模型保持一致，让 Workspace 本身可被 Git 管理，同时不把 Workspace 的业务事实藏在应用私有状态中；应用数据只保存最近打开记录等本地偏好。Postman 的 `.postman/resources.yaml` 仅作为导入来源，不作为 Trove 的运行时格式。Workspace 不增加持久化 UUID，以规范化根路径作为身份。
