use super::*;
use crate::{
    collection::{Collection, Header, Param, Request},
    draft::{RequestDraft, ResolvedBody},
    variables::VariableContext,
};

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Overrides {
    pub headers: BTreeMap<String, String>,
    pub query: BTreeMap<String, String>,
    /// OpenCollection body with literal json/text data or form-urlencoded name/value rows.
    pub body: Option<Value>,
}

fn apply(c: &mut Collection, r: &mut Request, o: Overrides) -> Result<(), String> {
    for (name, value) in o.headers {
        if name.is_empty()
            || name.contains(['{', '}', ':', ' ', '\r', '\n'])
            || value.contains(['\r', '\n'])
            || value.contains("{{")
            || [
                "host",
                "content-length",
                "transfer-encoding",
                "connection",
                "proxy-authorization",
            ]
            .iter()
            .any(|n| name.eq_ignore_ascii_case(n))
        {
            return Err("invalid header override".into());
        }
        // Preserve the original defaults for child requests, even if the parent replaces one.
        let mut inherited = Vec::new();
        c.defaults.headers.retain(|h| {
            if h.name.eq_ignore_ascii_case(&name) {
                inherited.push(h.clone());
                false
            } else {
                true
            }
        });
        if !inherited.is_empty() {
            for child in c.requests.values_mut() {
                child.headers.splice(..0, inherited.clone());
            }
        }
        r.headers.retain(|h| !h.name.eq_ignore_ascii_case(&name));
        r.headers.push(Header {
            name,
            value,
            disabled: false,
        });
    }
    for (name, value) in o.query {
        if name.is_empty() || name.contains("{{") || value.contains("{{") {
            return Err("invalid query override".into());
        }
        r.params
            .retain(|p| p.name != name || !matches!(p.kind.as_deref(), None | Some("query")));
        if let Some(url) = r.url.as_mut()
            && let Some((base, tail)) = url.split_once('?')
        {
            let (query, fragment) = tail
                .split_once('#')
                .map_or((tail, String::new()), |(q, f)| (q, format!("#{f}")));
            let filtered = query
                .split('&')
                .filter(|pair| {
                    !url::form_urlencoded::parse(pair.as_bytes()).any(|(key, _)| key == name)
                })
                .collect::<Vec<_>>()
                .join("&");
            *url = format!(
                "{base}{}{filtered}{fragment}",
                if filtered.is_empty() { "" } else { "?" }
            );
        }
        r.params.push(Param {
            name,
            value,
            disabled: false,
            kind: Some("query".into()),
        });
    }
    if let Some(body) = o.body {
        let valid = match body["type"].as_str() {
            Some("json" | "text") => body["data"].is_string(),
            Some("form-urlencoded") => body["data"].as_array().is_some_and(|rows| {
                rows.iter()
                    .all(|row| row["name"].is_string() && row["value"].is_string())
            }),
            _ => false,
        };
        if !valid || body["data"].to_string().contains("{{") {
            return Err("invalid body: use literal json, text or form-urlencoded".into());
        }
        r.body = Some(body);
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Mode {
    Preview,
    Config,
    Run,
}

pub(super) async fn inspect(
    server: &McpServer,
    input: RunRequestInput,
    mode: Mode,
) -> Result<Value, String> {
    let access = if mode == Mode::Run {
        Access::Run
    } else {
        Access::Read
    };
    let (ws, root) =
        resolve_collection_root(server, access, &input.workspace, &input.collection).await?;
    let history = server.history.clone();
    tokio::task::spawn_blocking(move || inspect_loaded(ws, root, input, mode, history))
        .await
        .map_err(|_| "execution task failed".to_string())?
}
fn inspect_loaded(
    ws: crate::workspace::Workspace,
    root: PathBuf,
    input: RunRequestInput,
    mode: Mode,
    history: history::History,
) -> Result<Value, String> {
    let mut c = crate::collection::load_collection(&root).map_err(|e| e.to_string())?;
    let env = if input.environment.is_empty() {
        None
    } else {
        Some(
            ws.environments
                .iter()
                .find(|e| e.name == input.environment)
                .ok_or("environment was not found")?
                .clone(),
        )
    };
    let mut r = c
        .resolve_request(&input.request)
        .map_err(|e| e.to_string())?
        .clone();
    let original = Redactions::for_request(
        &c,
        env.as_ref(),
        &r,
        &VariableContext::from_collection(&c, env.as_ref(), &r),
    );
    apply(&mut c, &mut r, input.overrides)?;
    let vars = VariableContext::from_collection(&c, env.as_ref(), &r);
    let mut mask = Redactions::for_request(&c, env.as_ref(), &r, &vars);
    mask.values.extend(original.values);
    mask.values = crate::redaction::normalize_redactions(mask.values);
    if mode == Mode::Config {
        let inherited = r.auth.as_ref().and_then(Value::as_str) == Some("inherit");
        let auth = if inherited {
            c.defaults.auth.as_ref()
        } else {
            r.auth.as_ref()
        };
        let scripts = |scripts: &[crate::collection::Script]| {
            scripts
                .iter()
                .map(|s| json!({"stage":format!("{:?}",s.stage),"code":mask.text(&s.code)}))
                .collect::<Vec<_>>()
        };
        let folders = c.script_folders(&r).into_iter().map(|folder| {
            json!({"path":folder.relative_path,"scripts":scripts(&folder.defaults.scripts)})
        }).collect::<Vec<_>>();
        let draft = RequestDraft::from_collection(&c, &r);
        return Ok(
            json!({"request":r.id,"status":format!("{:?}",r.status),"auth":{"inherited":inherited,"type":auth.and_then(|a|a["type"].as_str()).unwrap_or("none")},"headers":sanitized_headers(&draft.headers,&mask),"scripts":{"collection":scripts(&c.defaults.scripts),"folders":folders,"request":scripts(&r.scripts)}}),
        );
    }
    if mode == Mode::Preview {
        let d = RequestDraft::from_collection(&c, &r)
            .resolve(&vars)
            .map_err(|e| mask.text(&e.to_string()))?;
        let pairs = |items: &[(String, String)]| {
            items
                .iter()
                .map(|(k, v)| json!([k, mask.header(k, v)]))
                .collect::<Vec<_>>()
        };
        let body = match d.body {
            Some(ResolvedBody::Json(s) | ResolvedBody::Text(s)) => json!(mask.response(&s)),
            Some(ResolvedBody::FormUrlEncoded(p)) => json!(pairs(&p)),
            Some(ResolvedBody::Multipart(p)) => {
                json!(p.into_iter().map(|x| x.name).collect::<Vec<_>>())
            }
            Some(ResolvedBody::File { .. }) => json!("[file]"),
            None => Value::Null,
        };
        return Ok(
            json!({"request":r.id,"status":format!("{:?}",r.status),"scripts_executed":false,"method":d.method,"url":mask.url(&d.url),"query":pairs(&d.query),"headers":pairs(&d.headers),"body":body}),
        );
    }
    let executor = crate::execution::Executor::new(
        c.clone(),
        env.clone(),
        crate::script::ScriptOptions::default(),
        tokio::runtime::Handle::current(),
    )
    .map_err(|e| mask.text(&e.to_string()))?;
    let started = std::time::Instant::now();
    let (result, partial) =
        executor.execute_draft_traced(r.clone(), vars, crate::cancel::CancellationToken::new());
    let scope = history::Scope(input.workspace, ws.root, root);
    let result = match result {
        Ok(result) => result,
        Err(error) => {
            let mut failed = json!({
                "request":r.id,
                "error":mask.text(&error.to_string()),
                "duration_ms":started.elapsed().as_millis(),
            });
            if let crate::execution::ExecutionError::AfterScript {
                failure, response, ..
            } = &error
            {
                let updated =
                    Redactions::for_request(&c, env.as_ref(), &r, &failure.outcome.variables);
                mask.values.extend(updated.values);
                mask.names.extend(updated.names);
                mask.values = crate::redaction::normalize_redactions(mask.values);
                failed["status"] = json!(response.status);
                failed["truncated"] = json!(response.truncated);
                failed["body"] = json!(mask.response(&response.text()));
                failed["logs"] = json!(
                    failure
                        .outcome
                        .logs
                        .iter()
                        .map(|l| mask.text(&l.message))
                        .collect::<Vec<_>>()
                );
            }
            history.record(scope, &input.environment, &mut failed, timeline(&partial));
            return Ok(failed);
        }
    };
    let updated = Redactions::for_request(&c, env.as_ref(), &r, &result.variables);
    mask.values.extend(updated.values);
    mask.names.extend(updated.names);
    mask.values = crate::redaction::normalize_redactions(mask.values);
    let mut response = json!({
        "request":result.request_id,
        "status":result.response.status,
        "headers":result.response.headers.iter().map(|(k,v)|(k,mask.header(k,v))).collect::<Vec<_>>(),
        "body":mask.response(&result.response.text()),
        "truncated":result.response.truncated,
        "duration_ms":result.response.duration.as_millis(),
        "logs":result.logs.iter().map(|l|mask.text(&l.message)).collect::<Vec<_>>()
    });
    history.record(
        scope,
        &input.environment,
        &mut response,
        timeline(&result.trace),
    );
    Ok(response)
}

fn timeline(trace: &[crate::execution::TraceStep]) -> Value {
    Value::Array(
        trace
            .iter()
            .map(|s| {
                json!({
                    "request":s.request_id,
                    "method":s.method,
                    "status":s.response_status,
                    "duration_ms":s.duration_ms,
                    "failed":s.error.is_some()
                })
            })
            .collect(),
    )
}
