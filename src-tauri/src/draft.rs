use std::path::PathBuf;

use base64::Engine;
use serde_json::Value;

use crate::collection::{Collection, Header, Param, Request};
use crate::variables::{VariableContext, VariableError, scalar_to_string};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct RequestDraft {
    pub method: String,
    pub url: String,
    pub headers: Vec<Header>,
    pub params: Vec<Param>,
    pub body: Option<Value>,
    pub auth: Option<Value>,
    pub collection_auth: Option<Value>,
}

impl RequestDraft {
    /// Build the script-visible draft from collection defaults and the request.
    /// Values intentionally remain unresolved until `resolve` is called.
    pub fn from_collection(collection: &Collection, request: &Request) -> Self {
        let mut headers = collection.defaults.headers.clone();
        headers.extend(request.headers.iter().cloned());

        Self {
            method: request.method.clone().unwrap_or_default(),
            url: request.url.clone().unwrap_or_default(),
            headers,
            params: request.params.clone(),
            body: request.body.clone(),
            auth: request.auth.clone(),
            collection_auth: collection.defaults.auth.clone(),
        }
    }

    pub fn resolve(&self, variables: &VariableContext) -> Result<ResolvedRequest, DraftError> {
        let method = self.method.trim();
        if method.is_empty() {
            return Err(DraftError::MissingMethod);
        }
        if self.url.trim().is_empty() {
            return Err(DraftError::MissingUrl);
        }

        let mut url = self.url.clone();
        for param in &self.params {
            if param.disabled || param.kind.as_deref() != Some("path") {
                continue;
            }
            let name = variables.interpolate(&param.name)?;
            let value = variables.interpolate(&param.value)?;
            let encoded_name = format!("{{{{{name}}}}}");
            let colon_name = format!(":{name}");
            if url.contains(&encoded_name) {
                url = url.replace(&encoded_name, &value);
            } else {
                url = url.replace(&colon_name, &value);
            }
        }
        let url = variables.interpolate(&url)?;

        let mut headers = Vec::new();
        for header in &self.headers {
            if header.disabled {
                continue;
            }
            let name = variables.interpolate(&header.name)?;
            let value = variables.interpolate(&header.value)?;
            headers.push((name, value));
        }

        let mut query = Vec::new();
        for param in &self.params {
            if param.disabled {
                continue;
            }
            let name = variables.interpolate(&param.name)?;
            let value = variables.interpolate(&param.value)?;
            match param.kind.as_deref() {
                None | Some("query") => query.push((name, value)),
                Some("path") => {
                    // Path parameters are applied before URL interpolation above.
                }
                Some(other) => return Err(DraftError::UnsupportedParam(other.to_string())),
            }
        }

        if let Some(auth) = effective_auth(self.auth.as_ref(), self.collection_auth.as_ref())? {
            match auth_injection(auth, variables)? {
                Some(AuthInjection::Header(name, value)) => {
                    if !headers
                        .iter()
                        .any(|(existing, _)| existing.eq_ignore_ascii_case(&name))
                    {
                        headers.push((name, value));
                    }
                }
                Some(AuthInjection::Query(name, value))
                    if !query.iter().any(|(existing, _)| existing == &name) =>
                {
                    query.push((name, value));
                }
                Some(AuthInjection::Query(_, _)) => {}
                None => {}
            }
        }

        let body = self
            .body
            .as_ref()
            .map(|body| resolve_body(body, variables))
            .transpose()?;

        Ok(ResolvedRequest {
            method: method.to_string(),
            url,
            query,
            headers,
            body,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedRequest {
    pub method: String,
    pub url: String,
    pub query: Vec<(String, String)>,
    pub headers: Vec<(String, String)>,
    pub body: Option<ResolvedBody>,
}

impl ResolvedRequest {
    /// Header lookup is case-insensitive; the stored header keeps its original case.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(header_name, _)| header_name.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolvedBody {
    Json(String),
    Text(String),
    FormUrlEncoded(Vec<(String, String)>),
    Multipart(Vec<MultipartPart>),
    File {
        path: PathBuf,
        content_type: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MultipartPart {
    pub name: String,
    pub value: MultipartPartValue,
    pub content_type: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MultipartPartValue {
    Text(String),
    File(PathBuf),
}

fn effective_auth<'a>(
    request_auth: Option<&'a Value>,
    collection_auth: Option<&'a Value>,
) -> Result<Option<&'a Value>, DraftError> {
    match request_auth {
        None => Ok(None),
        Some(Value::String(value)) if value == "inherit" => Ok(collection_auth),
        Some(Value::String(value)) => Err(DraftError::UnsupportedAuth(value.clone())),
        Some(value @ Value::Object(_)) => Ok(Some(value)),
        Some(_) => Err(DraftError::InvalidAuth(
            "auth must be an object or `inherit`".to_string(),
        )),
    }
}

enum AuthInjection {
    Header(String, String),
    Query(String, String),
}

fn auth_injection(
    auth: &Value,
    variables: &VariableContext,
) -> Result<Option<AuthInjection>, DraftError> {
    let object = auth
        .as_object()
        .ok_or_else(|| DraftError::InvalidAuth("resolved auth must be an object".to_string()))?;
    let kind = object
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| DraftError::InvalidAuth("auth is missing a type".to_string()))?;

    match kind {
        "basic" => {
            let username = auth_field(object, "username", variables)?;
            let password = auth_field(object, "password", variables)?;
            let encoded =
                base64::engine::general_purpose::STANDARD.encode(format!("{username}:{password}"));
            Ok(Some(AuthInjection::Header(
                "Authorization".to_string(),
                format!("Basic {encoded}"),
            )))
        }
        "bearer" => {
            let token = auth_field(object, "token", variables)?;
            Ok(Some(AuthInjection::Header(
                "Authorization".to_string(),
                format!("Bearer {token}"),
            )))
        }
        "apikey" => api_key_injection(object, variables),
        "oauth2" => oauth2_injection(object, variables),
        other => Err(DraftError::UnsupportedAuth(other.to_string())),
    }
}

fn api_key_injection(
    object: &serde_json::Map<String, Value>,
    variables: &VariableContext,
) -> Result<Option<AuthInjection>, DraftError> {
    let name = required_auth_field(object, "key", variables)?;
    if name.is_empty() {
        return Err(DraftError::InvalidAuth(
            "API Key is missing a non-empty key name".to_string(),
        ));
    }
    let value = required_auth_field(object, "value", variables)?;
    match object
        .get("placement")
        .and_then(Value::as_str)
        .unwrap_or("header")
    {
        "header" => Ok(Some(AuthInjection::Header(name, value))),
        "query" => Ok(Some(AuthInjection::Query(name, value))),
        placement => Err(DraftError::InvalidAuth(format!(
            "unsupported API Key placement `{placement}`"
        ))),
    }
}

fn oauth2_injection(
    object: &serde_json::Map<String, Value>,
    variables: &VariableContext,
) -> Result<Option<AuthInjection>, DraftError> {
    let token_config = object
        .get("tokenConfig")
        .and_then(Value::as_object)
        .ok_or_else(|| {
            DraftError::InvalidAuth(
                "OAuth2 requires tokenConfig.id to reference an available token variable"
                    .to_string(),
            )
        })?;
    let token_id = token_config
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| !id.trim().is_empty())
        .ok_or_else(|| {
            DraftError::InvalidAuth(
                "OAuth2 requires tokenConfig.id to reference an available token variable"
                    .to_string(),
            )
        })?;
    let source = token_config
        .get("source")
        .and_then(Value::as_str)
        .unwrap_or("access_token");
    if !matches!(source, "access_token" | "id_token") {
        return Err(DraftError::InvalidAuth(format!(
            "unsupported OAuth2 token source `{source}`"
        )));
    }
    let token_value = variables.resolve_value(token_id)?;
    let token_value = token_value
        .as_object()
        .and_then(|tokens| tokens.get(source))
        .unwrap_or(&token_value);
    let token = token_value.as_str().ok_or_else(|| {
        DraftError::InvalidAuth(format!(
            "OAuth2 token variable `{token_id}` must contain a string `{source}` token"
        ))
    })?;

    let placement = token_config.get("placement").and_then(Value::as_object);
    if let Some(header) = placement.and_then(|placement| placement.get("header")) {
        let name = header
            .as_str()
            .filter(|name| !name.trim().is_empty())
            .ok_or_else(|| {
                DraftError::InvalidAuth("OAuth2 token header name must not be empty".to_string())
            })?;
        let value = if name.eq_ignore_ascii_case("authorization") {
            format!("Bearer {token}")
        } else {
            token.to_string()
        };
        return Ok(Some(AuthInjection::Header(name.to_string(), value)));
    }
    if let Some(query) = placement.and_then(|placement| placement.get("query")) {
        let name = query
            .as_str()
            .filter(|name| !name.trim().is_empty())
            .ok_or_else(|| {
                DraftError::InvalidAuth("OAuth2 token query name must not be empty".to_string())
            })?;
        return Ok(Some(AuthInjection::Query(
            name.to_string(),
            token.to_string(),
        )));
    }
    Ok(Some(AuthInjection::Header(
        "Authorization".to_string(),
        format!("Bearer {token}"),
    )))
}

fn required_auth_field(
    object: &serde_json::Map<String, Value>,
    key: &str,
    variables: &VariableContext,
) -> Result<String, DraftError> {
    let value = object
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| DraftError::InvalidAuth(format!("auth field `{key}` must be a string")))?;
    variables.interpolate(value).map_err(DraftError::from)
}

fn auth_field(
    object: &serde_json::Map<String, Value>,
    key: &str,
    variables: &VariableContext,
) -> Result<String, DraftError> {
    match object.get(key) {
        None => Ok(String::new()),
        Some(Value::String(value)) => Ok(variables.interpolate(value)?),
        Some(_) => Err(DraftError::InvalidAuth(format!(
            "auth field `{key}` must be a string"
        ))),
    }
}

fn resolve_body(body: &Value, variables: &VariableContext) -> Result<ResolvedBody, DraftError> {
    if body.is_array() {
        return Err(DraftError::UnsupportedBody("body variants".to_string()));
    }
    let kind = body
        .get("type")
        .and_then(Value::as_str)
        .ok_or(DraftError::MissingBodyData)?;
    let data = match body.get("data") {
        Some(data) => data,
        None if kind == "multipart-form" => return Ok(ResolvedBody::Multipart(Vec::new())),
        None => return Err(DraftError::MissingBodyData),
    };

    match kind {
        "json" => {
            let source = data.as_str().ok_or(DraftError::MissingBodyData)?;
            if source.trim().is_empty() {
                Ok(ResolvedBody::Json(String::new()))
            } else {
                Ok(ResolvedBody::Json(render_jsonc(source, variables)?))
            }
        }
        "text" => {
            let source = data.as_str().ok_or(DraftError::MissingBodyData)?;
            Ok(ResolvedBody::Text(variables.interpolate(source)?))
        }
        "form-urlencoded" => resolve_form_urlencoded(data, variables),
        "multipart-form" => resolve_multipart(data, variables),
        "file" => resolve_file_body(data, variables),
        other => Err(DraftError::UnsupportedBody(other.to_string())),
    }
}

fn resolve_form_urlencoded(
    data: &Value,
    variables: &VariableContext,
) -> Result<ResolvedBody, DraftError> {
    let entries = data
        .as_array()
        .ok_or_else(|| DraftError::InvalidBody("form data must be an array".to_string()))?;
    let mut pairs = Vec::new();
    for entry in entries {
        if entry
            .get("disabled")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            continue;
        }
        let name = entry
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| DraftError::InvalidBody("form field is missing a name".to_string()))?;
        let value = entry
            .get("value")
            .and_then(Value::as_str)
            .ok_or_else(|| DraftError::InvalidBody("form field is missing a value".to_string()))?;
        pairs.push((variables.interpolate(name)?, variables.interpolate(value)?));
    }
    Ok(ResolvedBody::FormUrlEncoded(pairs))
}

fn resolve_multipart(
    data: &Value,
    variables: &VariableContext,
) -> Result<ResolvedBody, DraftError> {
    let entries = data
        .as_array()
        .ok_or_else(|| DraftError::InvalidBody("multipart data must be an array".to_string()))?;
    let mut parts = Vec::new();
    for entry in entries {
        if entry
            .get("disabled")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            continue;
        }
        let name = entry.get("name").and_then(Value::as_str).ok_or_else(|| {
            DraftError::InvalidBody("multipart part is missing a name".to_string())
        })?;
        let name = variables.interpolate(name)?;
        let kind = entry.get("type").and_then(Value::as_str).ok_or_else(|| {
            DraftError::InvalidBody("multipart part is missing a type".to_string())
        })?;
        let content_type = entry
            .get("contentType")
            .and_then(Value::as_str)
            .map(|value| variables.interpolate(value))
            .transpose()?;
        let value = entry.get("value").ok_or_else(|| {
            DraftError::InvalidBody("multipart part is missing a value".to_string())
        })?;

        match kind {
            "text" => match value {
                Value::String(text) => parts.push(MultipartPart {
                    name,
                    value: MultipartPartValue::Text(variables.interpolate(text)?),
                    content_type,
                }),
                Value::Array(values) => {
                    for text in values {
                        let text = text.as_str().ok_or_else(|| {
                            DraftError::InvalidBody(
                                "multipart text value must be a string".to_string(),
                            )
                        })?;
                        parts.push(MultipartPart {
                            name: name.clone(),
                            value: MultipartPartValue::Text(variables.interpolate(text)?),
                            content_type: content_type.clone(),
                        });
                    }
                }
                _ => {
                    return Err(DraftError::InvalidBody(
                        "multipart text value must be a string or array".to_string(),
                    ));
                }
            },
            "file" => {
                let files: Vec<&str> = match value {
                    Value::String(path) => vec![path.as_str()],
                    Value::Array(values) => values
                        .iter()
                        .map(|value| value.as_str())
                        .collect::<Option<Vec<_>>>()
                        .ok_or_else(|| {
                            DraftError::InvalidBody(
                                "multipart file values must be strings".to_string(),
                            )
                        })?,
                    _ => {
                        return Err(DraftError::InvalidBody(
                            "multipart file value must be a string or array".to_string(),
                        ));
                    }
                };
                for path in files {
                    parts.push(MultipartPart {
                        name: name.clone(),
                        value: MultipartPartValue::File(PathBuf::from(
                            variables.interpolate(path)?,
                        )),
                        content_type: content_type.clone(),
                    });
                }
            }
            other => {
                return Err(DraftError::InvalidBody(format!(
                    "unknown multipart part type `{other}`"
                )));
            }
        }
    }
    Ok(ResolvedBody::Multipart(parts))
}

fn resolve_file_body(
    data: &Value,
    variables: &VariableContext,
) -> Result<ResolvedBody, DraftError> {
    let files = data
        .as_array()
        .ok_or_else(|| DraftError::InvalidBody("file body data must be an array".to_string()))?;
    let selected = files
        .iter()
        .find(|file| {
            file.get("selected")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        })
        .or_else(|| files.first())
        .ok_or(DraftError::MissingBodyData)?;
    let path = selected
        .get("filePath")
        .and_then(Value::as_str)
        .ok_or_else(|| DraftError::InvalidBody("file body is missing filePath".to_string()))?;
    let content_type = selected
        .get("contentType")
        .and_then(Value::as_str)
        .map(|value| variables.interpolate(value))
        .transpose()?;
    Ok(ResolvedBody::File {
        path: PathBuf::from(variables.interpolate(path)?),
        content_type,
    })
}

/// Render a JSONC request body into standard JSON.
///
/// Comments outside strings are removed, placeholders inside strings are
/// JSON-escaped, and placeholders in value position are serialized as complete
/// JSON values. The returned text is validated but never re-serialized, so
/// untouched numeric literals keep their exact spelling.
pub fn render_jsonc(source: &str, variables: &VariableContext) -> Result<String, DraftError> {
    let bytes = source.as_bytes();
    let mut output = String::with_capacity(source.len());
    let mut index = 0;

    while index < bytes.len() {
        match bytes[index] {
            b'"' => {
                let string_start = index;
                output.push('"');
                index += 1;
                let mut closed = false;

                while index < bytes.len() {
                    match bytes[index] {
                        b'\\' => {
                            output.push('\\');
                            index += 1;
                            let escaped = next_char(source, index)?;
                            output.push(escaped);
                            index += escaped.len_utf8();
                        }
                        b'"' => {
                            output.push('"');
                            index += 1;
                            closed = true;
                            break;
                        }
                        b'{' if bytes.get(index + 1) == Some(&b'{') => {
                            let (name, next) = parse_placeholder(source, index)?;
                            index = next;
                            let value = variables.resolve_value(&name)?;
                            let scalar = scalar_to_string(&value, &name)?;
                            output.push_str(&escape_json_string(&scalar));
                        }
                        _ => {
                            let character = next_char(source, index)?;
                            output.push(character);
                            index += character.len_utf8();
                        }
                    }
                }

                if !closed {
                    return Err(invalid_json(
                        source,
                        string_start,
                        "unterminated JSON string",
                    ));
                }
            }
            b'/' if bytes.get(index + 1) == Some(&b'/') => {
                index += 2;
                while index < bytes.len() && bytes[index] != b'\n' {
                    index += 1;
                }
                if index < bytes.len() {
                    output.push('\n');
                    index += 1;
                }
            }
            b'/' if bytes.get(index + 1) == Some(&b'*') => {
                let comment_start = index;
                index += 2;
                let mut closed = false;
                while index + 1 < bytes.len() {
                    if bytes[index] == b'*' && bytes[index + 1] == b'/' {
                        index += 2;
                        closed = true;
                        break;
                    }
                    index += 1;
                }
                if !closed {
                    return Err(invalid_json(
                        source,
                        comment_start,
                        "unterminated block comment",
                    ));
                }
                output.push(' ');
            }
            b'{' if bytes.get(index + 1) == Some(&b'{') => {
                let (name, next) = parse_placeholder(source, index)?;
                index = next;
                let value = variables.resolve_value(&name)?;
                output.push_str(
                    &serde_json::to_string(&value).expect("JSON values always serialize"),
                );
            }
            _ => {
                let character = next_char(source, index)?;
                output.push(character);
                index += character.len_utf8();
            }
        }
    }

    serde_json::from_str::<Value>(&output).map_err(|error| DraftError::InvalidJson {
        line: error.line(),
        column: error.column(),
        message: error.to_string(),
    })?;

    Ok(output)
}

fn next_char(source: &str, index: usize) -> Result<char, DraftError> {
    source[index..]
        .chars()
        .next()
        .ok_or_else(|| invalid_json(source, index, "unexpected end of input"))
}

fn parse_placeholder(source: &str, index: usize) -> Result<(String, usize), DraftError> {
    let after_open = &source[index + 2..];
    let Some(end) = after_open.find("}}") else {
        return Err(invalid_json(
            source,
            index,
            "unterminated variable placeholder",
        ));
    };
    let name = after_open[..end].trim();
    if name.is_empty() {
        return Err(VariableError::Missing {
            name: String::new(),
        }
        .into());
    }
    Ok((name.to_string(), index + 2 + end + 2))
}

fn escape_json_string(value: &str) -> String {
    let quoted = serde_json::to_string(value).expect("strings always serialize");
    quoted[1..quoted.len() - 1].to_string()
}

fn invalid_json(source: &str, byte: usize, message: &str) -> DraftError {
    let (line, column) = line_column(source, byte);
    DraftError::InvalidJson {
        line,
        column,
        message: message.to_string(),
    }
}

fn line_column(source: &str, byte: usize) -> (usize, usize) {
    let mut line = 1;
    let mut column = 1;
    for character in source[..byte].chars() {
        if character == '\n' {
            line += 1;
            column = 1;
        } else {
            column += 1;
        }
    }
    (line, column)
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum DraftError {
    #[error(transparent)]
    Variable(#[from] VariableError),
    #[error("request is missing a method")]
    MissingMethod,
    #[error("request is missing a URL")]
    MissingUrl,
    #[error("unsupported body type `{0}`")]
    UnsupportedBody(String),
    #[error("invalid body: {0}")]
    InvalidBody(String),
    #[error("unsupported parameter type `{0}`")]
    UnsupportedParam(String),
    #[error("unsupported authentication type `{0}`")]
    UnsupportedAuth(String),
    #[error("invalid authentication configuration: {0}")]
    InvalidAuth(String),
    #[error("body is missing data")]
    MissingBodyData,
    #[error("invalid JSON at line {line}, column {column}: {message}")]
    InvalidJson {
        line: usize,
        column: usize,
        message: String,
    },
}
