# Workspace 生命周期与共享环境

Trove 在打开没有 `workspace.yml` 的旧目录时，直接根据已有 Collection 生成 Workspace manifest，并保留旧目录内容；Workspace 的 `collections[].path` 支持 Workspace 外部的 Collection。Postman 导入同时支持将 manifest 中的整个 Postman Workspace 导入为一个 Trove Workspace，或只选择部分 Collection 导入到已有 Workspace。命名环境提升为 Workspace 级共享资源：只有 Workspace 根目录的 `environments/` 是运行时环境集合；在根目录尚不存在该目录时，旧 Collection 环境可以非破坏性迁移到 Workspace 根目录，同名同内容可以合并，同名不同内容不得静默覆盖，必须保留冲突并要求处理或增加来源前缀。根目录 `environments/` 一旦建立（包括空目录）即成为迁移边界，后续打开和成员变更不再扫描或恢复 Collection 环境。删除 Workspace 的默认动作只移除最近打开记录，不删除 Workspace 或 Collection 文件；Workspace 不增加持久化 UUID，以规范化根路径作为身份。
