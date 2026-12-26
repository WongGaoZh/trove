use crate::collection::{Collection, Environment, Request};
use crate::variables::VariableContext;
use serde_json::Value;
use std::collections::BTreeSet;

pub fn redact(text: &str, secrets: &[String]) -> String {
    let mut redacted = text.to_string();
    for secret in normalize_redactions(secrets.iter().cloned()) {
        redacted = redacted.replace(&secret, "***");
    }
    redacted
}

/// Redactions collected for one execution chain.
///
/// Values are kept separately from names: values replace literal credentials
/// in free-form text, while names let response/trace views mask a sensitive
/// header or parameter even when its value is not available in the variable
/// context. The execution layer owns this set for the duration of a chain and
/// never exposes it to callers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RedactionSet {
    pub values: Vec<String>,
    pub names: Vec<String>,
}

impl RedactionSet {
    pub fn from_request(
        collection: &Collection,
        request: &Request,
        environment: Option<&Environment>,
        variables: &VariableContext,
    ) -> Self {
        let secret_names = execution_secret_names(collection, request, environment);
        let mut values = redactions_for(&secret_names, variables);
        let mut names = secret_names
            .iter()
            .map(|name| name.to_ascii_lowercase())
            .collect::<Vec<_>>();

        // Resolve values after scripts have updated the context as well as
        // before they run. This covers nested placeholders and session values
        // that are not present in the original file layer.
        for name in &secret_names {
            if let Ok(value) = variables.resolve_value(name) {
                values.push(value_to_string(&value));
            }
        }

        let auth = auth_redactions(
            request.auth.as_ref(),
            collection.defaults.auth.as_ref(),
            variables,
        );
        values.extend(auth.values);
        names.extend(auth.names);

        // Literal credentials in sensitive headers and parameters are not
        // necessarily represented by a secret variable. Capture them too so
        // a script that logs its request metadata cannot bypass redaction.
        for header in &request.headers {
            if sensitive_header_with_names(&header.name, &names)
                && let Ok(value) = variables.interpolate(&header.value)
            {
                values.push(value);
            }
        }
        for parameter in &request.params {
            if sensitive_parameter(&parameter.name, &names)
                && let Ok(value) = variables.interpolate(&parameter.value)
            {
                values.push(value);
            }
        }

        Self {
            values: normalize_redactions(values),
            names: normalize_names(names),
        }
    }

    pub fn extend(&mut self, other: Self) {
        self.values.extend(other.values);
        self.names.extend(other.names);
        self.values = normalize_redactions(std::mem::take(&mut self.values));
        self.names = normalize_names(std::mem::take(&mut self.names));
    }
}

/// Collect names marked `secret` from every request that can participate in a
/// `bru.runRequest` chain. A child request's private variable is otherwise not
/// present in the parent's final context, so limiting this to the top-level
/// request would leave a child-only credential undiscoverable at the boundary.
pub fn execution_secret_names(
    collection: &Collection,
    request: &Request,
    environment: Option<&Environment>,
) -> Vec<String> {
    let mut names = BTreeSet::new();
    for variable in &collection.defaults.variables {
        if variable.secret {
            names.insert(variable.name.clone());
        }
    }
    for candidate in collection.requests.values().chain(std::iter::once(request)) {
        for variable in &candidate.variables {
            if variable.secret {
                names.insert(variable.name.clone());
            }
        }
    }
    if let Some(environment) = environment {
        for variable in &environment.variables {
            if variable.secret {
                names.insert(variable.name.clone());
            }
        }
    }
    names.into_iter().collect()
}

fn normalize_names(names: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut names = names
        .into_iter()
        .filter(|name| !name.trim().is_empty())
        .map(|name| name.to_ascii_lowercase())
        .collect::<Vec<_>>();
    names.sort();
    names.dedup();
    names
}

/// Replace secrets in arbitrary bytes while preserving binary response data.
pub fn redact_bytes(body: &[u8], secrets: &[String]) -> Vec<u8> {
    if let Ok(text) = std::str::from_utf8(body) {
        return redact(text, secrets).into_bytes();
    }

    let mut redacted = body.to_vec();
    for secret in normalize_redactions(secrets.iter().cloned()) {
        let needle = secret.as_bytes();
        let mut output = Vec::new();
        let mut remaining = redacted.as_slice();
        while let Some(index) = remaining
            .windows(needle.len())
            .position(|part| part == needle)
        {
            output.extend_from_slice(&remaining[..index]);
            output.extend_from_slice(b"***");
            remaining = &remaining[index + needle.len()..];
        }
        output.extend_from_slice(remaining);
        redacted = output;
    }
    redacted
}

pub fn normalize_redactions(secrets: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut redactions = secrets
        .into_iter()
        .filter(|secret| !secret.is_empty())
        .collect::<Vec<_>>();
    redactions.sort_by(|left, right| right.len().cmp(&left.len()).then_with(|| left.cmp(right)));
    redactions.dedup();
    redactions
}

pub fn redactions_for(secret_names: &[String], variables: &VariableContext) -> Vec<String> {
    let mut redactions = secret_names
        .iter()
        .flat_map(|name| {
            [
                &variables.environment_session,
                &variables.environment_private,
                &variables.environment_file,
                &variables.request_file,
                &variables.collection_defaults,
            ]
            .into_iter()
            .filter_map(|layer| layer.get(name))
            .map(value_to_string)
        })
        .collect::<Vec<_>>();
    redactions.extend(variables.dotenv_redactions());
    normalize_redactions(redactions)
}

#[derive(Debug, Clone, Default)]
pub struct AuthRedaction {
    pub values: Vec<String>,
    pub names: Vec<String>,
}

pub fn auth_redactions(
    request_auth: Option<&Value>,
    collection_auth: Option<&Value>,
    variables: &VariableContext,
) -> AuthRedaction {
    let auth = match request_auth {
        Some(Value::String(value)) if value == "inherit" => collection_auth,
        Some(Value::Object(_)) => request_auth,
        _ => None,
    };
    let Some(object) = auth.and_then(Value::as_object) else {
        return AuthRedaction::default();
    };
    let mut redaction = AuthRedaction::default();
    let mut add_value = |key: &str| {
        if let Some(value) = object
            .get(key)
            .and_then(Value::as_str)
            .and_then(|value| variables.interpolate(value).ok())
            && !value.is_empty()
        {
            redaction.values.push(value);
        }
    };
    let mut add_name = |value: &str| {
        if !value.trim().is_empty() {
            redaction.names.push(value.to_ascii_lowercase());
        }
    };

    match object.get("type").and_then(Value::as_str) {
        Some("basic") => {
            add_value("username");
            add_value("password");
        }
        Some("bearer") => add_value("token"),
        Some("apikey") => {
            add_value("value");
            if let Some(name) = object.get("key").and_then(Value::as_str) {
                add_name(name);
            }
        }
        Some("oauth2") => {
            let Some(token_config) = object.get("tokenConfig").and_then(Value::as_object) else {
                return redaction;
            };
            let token_id = token_config.get("id").and_then(Value::as_str).unwrap_or("");
            let source = token_config
                .get("source")
                .and_then(Value::as_str)
                .unwrap_or("access_token");
            if let Ok(value) = variables.resolve_value(token_id) {
                let token = value
                    .as_object()
                    .and_then(|tokens| tokens.get(source))
                    .unwrap_or(&value);
                if let Some(token) = token.as_str().filter(|token| !token.is_empty()) {
                    redaction.values.push(token.to_string());
                }
            }
            if let Some(placement) = token_config.get("placement").and_then(Value::as_object) {
                if let Some(name) = placement.get("header").and_then(Value::as_str) {
                    add_name(name);
                }
                if let Some(name) = placement.get("query").and_then(Value::as_str) {
                    add_name(name);
                }
            }
        }
        _ => {}
    }
    redaction.values = normalize_redactions(redaction.values);
    redaction.names.sort();
    redaction.names.dedup();
    redaction
}

pub fn value_to_string(value: &Value) -> String {
    match value {
        Value::String(value) => value.clone(),
        other => other.to_string(),
    }
}

pub fn sensitive_header(name: &str) -> bool {
    sensitive_header_with_names(name, &[])
}

pub fn sensitive_header_with_names(name: &str, extra_names: &[String]) -> bool {
    let name = name.to_ascii_lowercase();
    extra_names.iter().any(|candidate| candidate == &name)
        || matches!(
            name.as_str(),
            "authorization"
                | "cookie"
                | "set-cookie"
                | "proxy-authorization"
                | "x-omp-token"
                | "x-jwt-token"
                | "api-key"
                | "api_key"
                | "apikey"
                | "x-api-key"
                | "x-api-token"
                | "x-auth-token"
                | "x-access-token"
        )
        || name.ends_with("-token")
        || name.ends_with("_token")
        || name.ends_with("-secret")
        || name.ends_with("_secret")
}

pub fn sensitive_parameter(name: &str, extra_names: &[String]) -> bool {
    let name = name.to_ascii_lowercase();
    extra_names.iter().any(|candidate| candidate == &name)
        || matches!(
            name.as_str(),
            "api-key"
                | "api_key"
                | "apikey"
                | "access_token"
                | "access-token"
                | "id_token"
                | "id-token"
                | "client_secret"
                | "client-secret"
                | "password"
                | "secret"
        )
        || name.ends_with("_token")
        || name.ends_with("-token")
}
