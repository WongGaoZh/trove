use crate::collection::{Collection, Environment, Request};
use crate::redaction;
use crate::variables::VariableContext;
use serde_json::Value;

pub(super) struct Redactions {
    pub values: Vec<String>,
    pub names: Vec<String>,
}

fn sensitive_name(name: &str, names: &[String]) -> bool {
    let normalized = name.to_ascii_lowercase().replace(['-', '_', ' '], "");
    redaction::sensitive_header(name)
        || names
            .iter()
            .any(|candidate| candidate.eq_ignore_ascii_case(name))
        || redaction::sensitive_parameter(name, names)
        || [
            "password",
            "passwd",
            "secret",
            "token",
            "authorization",
            "cookie",
            "apikey",
            "credential",
        ]
        .iter()
        .any(|marker| normalized.contains(marker))
}

fn add_value(values: &mut Vec<String>, value: &str, variables: &VariableContext) {
    if !value.is_empty() {
        values.push(value.to_string());
        if let Ok(resolved) = variables.interpolate(value) {
            values.push(resolved);
        }
        if let Some((scheme, token)) = value.split_once(' ')
            && matches!(scheme.to_ascii_lowercase().as_str(), "bearer" | "basic")
            && !token.is_empty()
        {
            values.push(token.to_string());
        }
    }
}

fn collect_body(value: &Value, values: &mut Vec<String>, variables: &VariableContext) {
    match value {
        Value::Object(object) => {
            let named_secret = object
                .get("name")
                .and_then(Value::as_str)
                .is_some_and(|name| sensitive_name(name, &[]));
            for (key, value) in object {
                if sensitive_name(key, &[]) || (named_secret && key == "value") {
                    if let Some(text) = value.as_str() {
                        add_value(values, text, variables);
                    }
                } else {
                    collect_body(value, values, variables);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_body(item, values, variables);
            }
        }
        Value::String(text) => {
            if let Ok(parsed @ (Value::Object(_) | Value::Array(_))) = serde_json::from_str(text) {
                collect_body(&parsed, values, variables);
            }
        }
        _ => {}
    }
}

fn query_pairs(url: &str) -> impl Iterator<Item = (String, String)> + '_ {
    url.split_once('?')
        .map(|(_, query)| query.split('#').next().unwrap_or(""))
        .into_iter()
        .flat_map(|query| url::form_urlencoded::parse(query.as_bytes()).into_owned())
}

impl Redactions {
    pub(super) fn for_request(
        collection: &Collection,
        environment: Option<&Environment>,
        request: &Request,
        variables: &VariableContext,
    ) -> Self {
        let secret_names = environment
            .into_iter()
            .flat_map(|env| &env.variables)
            .chain(collection.defaults.variables.iter())
            .chain(request.variables.iter())
            .filter(|variable| variable.secret || sensitive_name(&variable.name, &[]))
            .map(|variable| variable.name.clone())
            .collect::<Vec<_>>();
        let auth = redaction::auth_redactions(
            request.auth.as_ref(),
            collection.defaults.auth.as_ref(),
            variables,
        );
        let mut values = redaction::redactions_for(&secret_names, variables);
        values.extend(auth.values);
        let names = auth.names;
        for header in collection.defaults.headers.iter().chain(&request.headers) {
            if sensitive_name(&header.name, &names) {
                add_value(&mut values, &header.value, variables);
            }
        }
        for param in &request.params {
            if sensitive_name(&param.name, &names) {
                add_value(&mut values, &param.value, variables);
            }
        }
        if let Some(url) = &request.url {
            for (name, value) in query_pairs(url) {
                if sensitive_name(&name, &names) {
                    add_value(&mut values, &value, variables);
                }
            }
        }
        if let Some(body) = &request.body {
            collect_body(body, &mut values, variables);
            if body.get("type").and_then(Value::as_str) == Some("json")
                && let Some(source) = body.get("data").and_then(Value::as_str)
                && let Ok(rendered) = crate::draft::render_jsonc(source, variables)
                && let Ok(parsed) = serde_json::from_str::<Value>(&rendered)
            {
                collect_body(&parsed, &mut values, variables);
            }
        }
        let encoded = values
            .iter()
            .flat_map(|value| {
                [
                    url::form_urlencoded::byte_serialize(value.as_bytes()).collect::<String>(),
                    url::form_urlencoded::Serializer::new(String::new())
                        .append_pair("", value)
                        .finish()
                        .trim_start_matches('=')
                        .to_string(),
                ]
            })
            .collect::<Vec<_>>();
        values.extend(encoded);
        Self {
            values: redaction::normalize_redactions(values),
            names,
        }
    }

    pub(super) fn text(&self, text: &str) -> String {
        redaction::redact(text, &self.values)
    }

    pub(super) fn header(&self, name: &str, value: &str) -> String {
        if sensitive_name(name, &self.names) {
            "***".into()
        } else {
            self.text(value)
        }
    }

    pub(super) fn parameter(&self, name: &str, value: &str) -> String {
        self.header(name, value)
    }

    pub(super) fn response(&self, text: &str) -> String {
        if let Ok(parsed @ (Value::Object(_) | Value::Array(_))) = serde_json::from_str(text) {
            let sanitized = self.body(&parsed);
            if sanitized != parsed {
                return sanitized.to_string();
            }
        }
        self.text(text)
    }

    pub(super) fn url(&self, source: &str) -> String {
        let (base, query) = source
            .split_once('?')
            .map_or((source, None), |(base, query)| (base, Some(query)));
        let base = if let Some((scheme, rest)) = base.split_once("://") {
            if let Some((authority, path)) = rest.split_once('/') {
                let authority = authority
                    .rsplit_once('@')
                    .map_or(authority, |(_, host)| host);
                format!("{scheme}://{authority}/{path}")
            } else {
                let authority = rest.rsplit_once('@').map_or(rest, |(_, host)| host);
                format!("{scheme}://{authority}")
            }
        } else {
            base.to_string()
        };
        let Some(query) = query else {
            return self.text(&base);
        };
        let (query, fragment) = query
            .split_once('#')
            .map_or((query, None), |(query, fragment)| (query, Some(fragment)));
        let query = query
            .split('&')
            .map(|pair| {
                let Some((name, value)) = pair.split_once('=') else {
                    return self.text(pair);
                };
                let decoded = url::form_urlencoded::parse(name.as_bytes())
                    .next()
                    .map(|(name, _)| name.into_owned())
                    .unwrap_or_else(|| name.to_string());
                if sensitive_name(&decoded, &self.names) {
                    format!("{name}=***")
                } else {
                    format!("{name}={}", self.text(value))
                }
            })
            .collect::<Vec<_>>()
            .join("&");
        let fragment = fragment
            .map(|fragment| format!("#{}", self.text(fragment)))
            .unwrap_or_default();
        format!("{}?{query}{fragment}", self.text(&base))
    }

    pub(super) fn body(&self, value: &Value) -> Value {
        match value {
            Value::Object(object) => {
                let named_secret = object
                    .get("name")
                    .and_then(Value::as_str)
                    .is_some_and(|name| sensitive_name(name, &self.names));
                let json_body = object.get("type").and_then(Value::as_str) == Some("json");
                Value::Object(
                    object
                        .iter()
                        .map(|(key, value)| {
                            let value = if json_body
                                && key == "data"
                                && value.as_str().is_some_and(|source| {
                                    !source.trim().is_empty()
                                        && serde_json::from_str::<Value>(source).is_err()
                                }) {
                                Value::String("[JSONC omitted]".into())
                            } else if sensitive_name(key, &self.names)
                                || (named_secret && key == "value")
                            {
                                Value::String("***".into())
                            } else {
                                self.body(value)
                            };
                            (key.clone(), value)
                        })
                        .collect(),
                )
            }
            Value::Array(items) => Value::Array(items.iter().map(|item| self.body(item)).collect()),
            Value::String(text) => {
                if let Ok(parsed @ (Value::Object(_) | Value::Array(_))) =
                    serde_json::from_str(text)
                {
                    let sanitized = self.body(&parsed);
                    if sanitized != parsed {
                        return Value::String(sanitized.to_string());
                    }
                }
                Value::String(self.text(text))
            }
            _ => value.clone(),
        }
    }
}
