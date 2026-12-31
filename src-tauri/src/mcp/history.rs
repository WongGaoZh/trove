use super::*;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct HistoryInput {
    pub workspace: String,
    pub collection: String,
    pub request: Option<String>,
    /// Optional run ID for a single snapshot or timeline.
    pub run_id: Option<String>,
}
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct CompareInput {
    pub workspace: String,
    pub collection: String,
    pub before: String,
    pub after: String,
}
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Scope(pub String, pub PathBuf, pub PathBuf);
#[derive(Debug)]
struct Snapshot {
    scope: Scope,
    summary: Value,
    response: Value,
    timeline: Value,
    size: usize,
}
#[derive(Debug, Default, Clone)]
pub(super) struct History(Arc<Mutex<VecDeque<Snapshot>>>);

impl History {
    pub(super) fn record(&self, scope: Scope, env: &str, response: &mut Value, timeline: Value) {
        let id = uuid::Uuid::new_v4().to_string();
        response["run_id"] = json!(id);
        let summary = json!({
            "run_id":id,"request":response["request"],"environment":env,
            "status":response["status"],"duration_ms":response["duration_ms"],
            "failed":response.get("error").is_some(),"truncated":response["truncated"],
            "timestamp_ms":SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis()
        });
        let mut saved = response.clone();
        if let Some(error) = saved.as_object_mut().and_then(|v| v.remove("error")) {
            saved["execution_error"] = error;
        }
        if saved.to_string().len() > 1024 * 1024 {
            saved = summary.clone();
            saved["snapshot_omitted"] = json!(true);
        }
        let size = saved.to_string().len() + timeline.to_string().len() + summary.to_string().len();
        let mut entries = self.0.lock().unwrap_or_else(|e| e.into_inner());
        entries.push_front(Snapshot {
            scope,
            summary,
            response: saved,
            timeline,
            size,
        });
        while entries.len() > 50 || entries.iter().map(|e| e.size).sum::<usize>() > 8 * 1024 * 1024
        {
            entries.pop_back();
        }
    }
    pub(super) async fn read(
        &self,
        server: &McpServer,
        input: HistoryInput,
        timeline: bool,
    ) -> Result<Value, String> {
        let scope = scope(server, &input.workspace, &input.collection).await?;
        let entries = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let mut matches = entries.iter().filter(|e| {
            e.scope == scope
                && input
                    .request
                    .as_ref()
                    .is_none_or(|r| e.summary["request"] == *r)
                && input
                    .run_id
                    .as_ref()
                    .is_none_or(|id| e.summary["run_id"] == *id)
        });
        if timeline || input.run_id.is_some() {
            let entry = matches.next().ok_or("history entry not found")?;
            return Ok(if timeline {
                json!({"summary":entry.summary,"steps":entry.timeline})
            } else {
                entry.response.clone()
            });
        }
        Ok(json!({"scope":"mcp_session","runs":matches.map(|e|&e.summary).collect::<Vec<_>>()}))
    }
    pub(super) async fn compare(
        &self,
        server: &McpServer,
        input: CompareInput,
    ) -> Result<Value, String> {
        let scope = scope(server, &input.workspace, &input.collection).await?;
        let (a, b) = {
            let entries = self.0.lock().unwrap_or_else(|e| e.into_inner());
            let get = |id: &str| {
                entries
                    .iter()
                    .find(|e| e.scope == scope && e.summary["run_id"] == id)
                    .map(|e| e.response.clone())
                    .ok_or("history entry not found")
            };
            (get(&input.before)?, get(&input.after)?)
        };
        let normalize = |v: &Value| -> Result<Value, String> {
            if v["snapshot_omitted"] == true || v["truncated"] == true || !v["body"].is_string() {
                return Err("invalid comparison: incomplete response".into());
            }
            let body = serde_json::from_str::<Value>(v["body"].as_str().unwrap_or_default())
                .unwrap_or_else(|_| v["body"].clone());
            Ok(json!({"status":v["status"],"headers":v["headers"],"body":body}))
        };
        let mut changes = Vec::new();
        diff(
            "",
            Some(&normalize(&a)?),
            Some(&normalize(&b)?),
            &mut changes,
        );
        let truncated = changes.len() > 100;
        changes.truncate(100);
        Ok(
            json!({"changes":changes,"truncated":truncated,"duration_ms":[a["duration_ms"],b["duration_ms"]]}),
        )
    }
}
async fn scope(server: &McpServer, alias: &str, collection: &str) -> Result<Scope, String> {
    let (ws, root) = resolve_collection_root(server, Access::Run, alias, collection).await?;
    Ok(Scope(alias.to_owned(), ws.root, root))
}
fn diff(path: &str, a: Option<&Value>, b: Option<&Value>, out: &mut Vec<Value>) {
    if out.len() > 100 || a == b {
        return;
    }
    match (a,b){
 (Some(Value::Object(x)),Some(Value::Object(y)))=>{
 for key in x.keys().chain(y.keys().filter(|k|!x.contains_key(*k))){
 let part=key.replace('~',"~0").replace('/',"~1");
 diff(&format!("{path}/{part}"),x.get(key),y.get(key),out);
 }
 }
 (Some(Value::Array(x)),Some(Value::Array(y)))=>{
 for i in 0..x.len().max(y.len()){diff(&format!("{path}/{i}"),x.get(i),y.get(i),out)}
 }
 _=>out.push(json!({"path":path,"kind":if a.is_none(){"added"}else if b.is_none(){"removed"}else{"changed"},"before":a,"after":b}))
 }
}
