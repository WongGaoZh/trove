use super::*;
use crate::collection::{Collection, DiagnosticKind, RequestStatus, load_collection};
use crate::workspace::Workspace;
use serde_json::{Value, json};

#[derive(Debug, Clone, Deserialize, JsonSchema, Default)]
#[serde(deny_unknown_fields)]
pub struct SearchInput {
    pub workspace: String,
    /// Omit to search all collections.
    pub collection: Option<String>,
    /// Case-insensitive terms in name, path or sanitized URL.
    pub query: Option<String>,
    pub method: Option<String>,
    pub folder: Option<String>,
    pub offset: Option<usize>,
    /// 1..100, default 25.
    pub limit: Option<usize>,
    /// Select collection, path, name, method, url and/or status.
    pub fields: Option<Vec<String>>,
}

pub(super) fn diagnostics(c: &Collection) -> Vec<Value> {
    c.diagnostics()
        .iter()
        .map(|d| diagnostic(&c.root, d))
        .collect()
}
fn diagnostic(root: &Path, d: &crate::collection::Diagnostic) -> Value {
    let path = d.path.strip_prefix(root).unwrap_or(&d.path);
    let hint = match d.kind {
        DiagnosticKind::InvalidYaml => "检查 YAML 缩进和引号",
        DiagnosticKind::SchemaViolation => {
            "按 OpenCollection 字段类型修改，数字字段不要使用空字符串"
        }
        DiagnosticKind::MissingExecutionField => "补齐执行必需字段",
        DiagnosticKind::UnsupportedFeature => "移除不支持的配置或脚本阶段",
        DiagnosticKind::DuplicatePath => "为重复请求设置不同路径",
        DiagnosticKind::Io => "检查文件是否存在及读取权限",
    };
    let message = match d.kind {
        DiagnosticKind::SchemaViolation => d
            .message
            .split_once(" is not of type ")
            .map(|(_, ty)| format!("字段类型错误，预期 {ty}"))
            .unwrap_or_else(|| "字段不符合 OpenCollection 规范".into()),
        DiagnosticKind::InvalidYaml => "YAML 解析失败".into(),
        DiagnosticKind::Io => "无法读取文件".into(),
        _ => d.message.clone(),
    };
    json!({"path":path,"field":d.field,"kind":format!("{:?}",d.kind),"message":message,"hint":hint,"blocking":d.blocks_execution})
}

pub(super) fn validation(c: &Collection) -> Value {
    let blocked: Vec<_> = c
        .requests
        .values()
        .filter(|r| r.status == RequestStatus::Blocked)
        .map(|r| &r.id)
        .collect();
    json!({"total":c.requests.len(),"blocked":blocked,"diagnostics":diagnostics(c),"valid":blocked.is_empty() && c.diagnostics().is_empty()})
}

pub(super) async fn search(
    server: &McpServer,
    input: SearchInput,
    list: bool,
) -> Result<Value, String> {
    let ws = server.workspace(&input.workspace, Access::Read).await?;
    tokio::task::spawn_blocking(move || search_loaded(ws, input, list))
        .await
        .map_err(|_| "search task failed".to_string())?
}
fn search_loaded(ws: Workspace, input: SearchInput, list: bool) -> Result<Value, String> {
    let offset = input.offset.unwrap_or_default();
    let legacy = list && input.limit.is_none() && input.offset.is_none();
    let limit = if legacy {
        usize::MAX
    } else {
        input.limit.unwrap_or(25)
    };
    if !legacy && !(1..=100).contains(&limit) {
        return Err("invalid limit: expected 1..100".into());
    }
    let allowed = ["collection", "path", "name", "method", "url", "status"];
    if input
        .fields
        .as_ref()
        .is_some_and(|fs| fs.is_empty() || fs.iter().any(|f| !allowed.contains(&f.as_str())))
    {
        return Err("invalid fields".into());
    }
    let query = input.query.unwrap_or_default().to_lowercase();
    let folder = input
        .folder
        .unwrap_or_default()
        .trim_matches('/')
        .to_lowercase();
    let mut rows = Vec::new();
    let mut total = 0;
    let mut issues = Vec::new();
    let mut matched = false;
    let mut issue_count = 0;
    for member in &ws.members {
        let path = collection_display_path(&ws, &member.path);
        if input.collection.as_ref().is_some_and(|v| {
            v != &path
                && v != &member.path.to_string_lossy()
                && !(v == "." && member.path == ws.root)
        }) {
            continue;
        }
        matched = true;
        let c = match load_collection(&member.path) {
            Ok(c) => c,
            Err(_) if !list => {
                issue_count += 1;
                issues.push(json!({"collection":path,"message":"无法加载集合"}));
                continue;
            }
            Err(e) => return Err(e.to_string()),
        };
        for mut d in diagnostics(&c) {
            issue_count += 1;
            if legacy {
                issues.push(d["message"].take());
            } else if issues.len() < 10 {
                d["collection"] = json!(path);
                issues.push(d);
            }
        }
        for r in c.requests.values() {
            if input.method.as_ref().is_some_and(|m| {
                !r.method
                    .as_deref()
                    .unwrap_or_default()
                    .eq_ignore_ascii_case(m)
            }) || (!folder.is_empty() && !r.id.to_lowercase().starts_with(&format!("{folder}/")))
            {
                continue;
            }
            let include_url = input
                .fields
                .as_ref()
                .is_none_or(|fields| fields.iter().any(|f| f == "url"));
            let url = r
                .url
                .as_ref()
                .filter(|_| {
                    !query.is_empty() || (include_url && total >= offset && rows.len() < limit)
                })
                .map(|u| {
                    let vars = crate::variables::VariableContext::from_collection(&c, None, r);
                    Redactions::for_request(&c, None, r, &vars).url(u)
                });
            if !query.is_empty() {
                let haystack =
                    format!("{} {} {}", r.name, r.id, url.as_deref().unwrap_or_default())
                        .to_lowercase();
                if !query.split_whitespace().all(|term| haystack.contains(term)) {
                    continue;
                }
            }
            total += 1;
            if total <= offset || rows.len() >= limit {
                continue;
            }
            let mut row = json!({"collection":path,"path":r.id,"name":r.name,"method":r.method,"url":url,"status":format!("{:?}",r.status)});
            if let Some(fields) = &input.fields {
                row.as_object_mut()
                    .unwrap()
                    .retain(|k, _| fields.contains(k));
            } else if list {
                row.as_object_mut().unwrap().remove("collection");
            }
            rows.push(row);
        }
    }
    if !matched && input.collection.is_some() {
        return Err("collection was not found".into());
    }
    let next = offset.saturating_add(rows.len());
    Ok(
        json!({"workspace":input.workspace,"collection":input.collection,"requests":rows,"total":total,"offset":offset,"next_offset":(next<total).then_some(next),"diagnostics":issues,"diagnostic_count":issue_count}),
    )
}
