use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

use reqwest::header::{CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue, LOCATION};
use reqwest::multipart::{Form, Part};
use reqwest::{Body, Client, Identity, Method};
use serde_json::Value;
use tokio_util::io::ReaderStream;
use url::Url;

use crate::cancel::CancellationToken;
use crate::draft::{MultipartPart, MultipartPartValue, ResolvedBody, ResolvedRequest};

pub const DEFAULT_TIMEOUT_MILLIS: u64 = 30_000;
pub const MAX_RESPONSE_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Timeout {
    Millis(u64),
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HttpOptions {
    pub timeout: Timeout,
    pub follow_redirects: bool,
    pub max_redirects: usize,
    pub forward_authorization_header: bool,
}

impl Default for HttpOptions {
    fn default() -> Self {
        Self {
            timeout: Timeout::Millis(DEFAULT_TIMEOUT_MILLIS),
            follow_redirects: true,
            max_redirects: 5,
            forward_authorization_header: false,
        }
    }
}

impl HttpOptions {
    /// Resolve the effective timeout.
    ///
    /// Request settings use direct keys. Collection defaults normally use the
    /// same keys under `request.settings`; older fixtures may nest them under
    /// `http`. Missing or `inherit` falls through to the next layer.
    pub fn from_settings(
        request_settings: Option<&Value>,
        collection_settings: Option<&Value>,
    ) -> Result<Self, HttpError> {
        let request_timeout = request_settings.and_then(|settings| settings.get("timeout"));
        let collection_timeout = collection_setting(collection_settings, "timeout");

        let selected = if request_timeout.is_some() && !is_inherit(request_timeout) {
            request_timeout
        } else if collection_timeout.is_some() && !is_inherit(collection_timeout) {
            collection_timeout
        } else {
            None
        };

        let timeout = match selected {
            None => Timeout::Millis(DEFAULT_TIMEOUT_MILLIS),
            Some(Value::Number(number)) => {
                let millis = number.as_u64().ok_or_else(|| {
                    HttpError::InvalidTimeout(format!(
                        "timeout must be a non-negative integer: {number}"
                    ))
                })?;
                if millis == 0 {
                    Timeout::None
                } else {
                    Timeout::Millis(millis)
                }
            }
            Some(value) => return Err(HttpError::InvalidTimeout(value.to_string())),
        };

        Ok(Self {
            timeout,
            follow_redirects: bool_setting(
                request_settings,
                collection_settings,
                "followRedirects",
                true,
            )?,
            max_redirects: number_setting(request_settings, collection_settings, "maxRedirects", 5)?
                as usize,
            forward_authorization_header: bool_setting(
                request_settings,
                collection_settings,
                "forwardAuthorizationHeader",
                false,
            )?,
        })
    }
}

fn setting<'a>(
    request_settings: Option<&'a Value>,
    collection_settings: Option<&'a Value>,
    key: &str,
) -> Option<&'a Value> {
    let request = request_settings
        .and_then(|settings| settings.get(key))
        .filter(|value| !is_inherit(Some(value)));
    request.or_else(|| {
        collection_setting(collection_settings, key).filter(|value| !is_inherit(Some(value)))
    })
}

/// Collection defaults live under `request.settings` in OpenCollection, but
/// older fixtures and saved files may nest them under `http`.
fn collection_setting<'a>(settings: Option<&'a Value>, key: &str) -> Option<&'a Value> {
    settings.and_then(|settings| {
        settings
            .get(key)
            .or_else(|| settings.pointer(&format!("/http/{key}")))
    })
}

fn bool_setting(
    request_settings: Option<&Value>,
    collection_settings: Option<&Value>,
    key: &str,
    default: bool,
) -> Result<bool, HttpError> {
    match setting(request_settings, collection_settings, key) {
        None => Ok(default),
        Some(Value::Bool(value)) => Ok(*value),
        Some(value) => Err(HttpError::InvalidSetting(format!("{key}: {value}"))),
    }
}

fn number_setting(
    request_settings: Option<&Value>,
    collection_settings: Option<&Value>,
    key: &str,
    default: u64,
) -> Result<u64, HttpError> {
    match setting(request_settings, collection_settings, key) {
        None => Ok(default),
        Some(Value::Number(value)) => value
            .as_u64()
            .ok_or_else(|| HttpError::InvalidSetting(format!("{key}: {value}"))),
        Some(value) => Err(HttpError::InvalidSetting(format!("{key}: {value}"))),
    }
}

fn is_inherit(value: Option<&Value>) -> bool {
    matches!(value, Some(Value::String(value)) if value == "inherit")
}

fn configure_proxy(
    builder: reqwest::ClientBuilder,
    proxy: &Value,
) -> Result<reqwest::ClientBuilder, HttpError> {
    if proxy
        .get("disabled")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return Ok(builder.no_proxy());
    }
    if proxy
        .get("inherit")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        // Keep reqwest's automatic system proxy detection enabled. It reads the
        // OS proxy configuration and the HTTP_PROXY/HTTPS_PROXY/NO_PROXY
        // variables, falling back to a direct connection when none are set.
        return Ok(builder);
    }

    let config = proxy
        .get("config")
        .ok_or_else(|| HttpError::InvalidProxy("proxy is missing config".to_string()))?;
    let hostname = config
        .get("hostname")
        .and_then(Value::as_str)
        .ok_or_else(|| HttpError::InvalidProxy("proxy is missing hostname".to_string()))?;
    let port = config
        .get("port")
        .and_then(Value::as_u64)
        .ok_or_else(|| HttpError::InvalidProxy("proxy is missing port".to_string()))?;
    let protocol = config
        .get("protocol")
        .and_then(Value::as_str)
        .unwrap_or("http");
    if !matches!(protocol, "http" | "https") {
        return Err(HttpError::UnsupportedProxy(format!(
            "proxy protocol `{protocol}` is not supported"
        )));
    }

    let url = format!("{protocol}://{hostname}:{port}");
    let mut configured =
        reqwest::Proxy::all(&url).map_err(|error| HttpError::InvalidProxy(error.to_string()))?;

    if let Some(auth) = config.get("auth").filter(|auth| {
        !auth
            .get("disabled")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }) {
        let username = auth.get("username").and_then(Value::as_str).unwrap_or("");
        let password = auth.get("password").and_then(Value::as_str).unwrap_or("");
        configured = configured.basic_auth(username, password);
    }

    if let Some(bypass) = config
        .get("bypassProxy")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
    {
        configured = configured.no_proxy(reqwest::NoProxy::from_string(bypass));
    }

    Ok(builder.proxy(configured))
}

#[derive(Clone)]
pub struct HttpClient {
    client: Client,
    certified_clients: Vec<(String, Result<Client, String>)>,
    collection_root: Option<PathBuf>,
}

#[derive(Debug, Clone, Default)]
pub struct HttpClientOptions {
    pub proxy: Option<Value>,
    pub ca_file: Option<PathBuf>,
    pub collection_root: Option<PathBuf>,
    pub client_certificates: Vec<Value>,
}

impl HttpClient {
    pub fn new() -> Result<Self, HttpError> {
        Self::with_options(HttpClientOptions::default())
    }

    pub fn with_proxy(proxy: Option<Value>) -> Result<Self, HttpError> {
        Self::with_options(HttpClientOptions {
            proxy,
            ca_file: None,
            collection_root: None,
            client_certificates: Vec::new(),
        })
    }

    pub fn with_options(options: HttpClientOptions) -> Result<Self, HttpError> {
        let client = build_client(&options, None)?;
        let mut certified_clients = Vec::new();
        for certificate in &options.client_certificates {
            if certificate
                .get("disabled")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                continue;
            }
            let domain = certificate
                .get("domain")
                .and_then(Value::as_str)
                .filter(|domain| !domain.trim().is_empty())
                .ok_or_else(|| {
                    HttpError::InvalidCertificate(
                        "client certificate is missing a domain".to_string(),
                    )
                })?;
            let client = load_client_identity(certificate, options.collection_root.as_deref())
                .and_then(|(identity, use_rustls)| {
                    build_client(&options, Some((identity, use_rustls)))
                })
                .map_err(|error| error.to_string());
            certified_clients.push((
                domain
                    .to_ascii_lowercase()
                    .trim_end_matches('.')
                    .to_string(),
                client,
            ));
        }
        Ok(Self {
            client,
            certified_clients,
            collection_root: options.collection_root,
        })
    }

    pub async fn execute(
        &self,
        request: &ResolvedRequest,
        options: HttpOptions,
    ) -> Result<HttpResponse, HttpError> {
        self.execute_cancellable(request, options, &CancellationToken::new())
            .await
    }

    pub async fn execute_cancellable(
        &self,
        request: &ResolvedRequest,
        options: HttpOptions,
        cancel: &CancellationToken,
    ) -> Result<HttpResponse, HttpError> {
        if cancel.is_cancelled() {
            return Err(HttpError::Cancelled);
        }
        let mut url =
            Url::parse(&request.url).map_err(|error| HttpError::InvalidUrl(error.to_string()))?;
        append_query(&mut url, &request.query);
        let started = Instant::now();
        let mut method = Method::from_bytes(request.method.as_bytes())
            .map_err(|_| HttpError::InvalidMethod(request.method.clone()))?;
        let mut headers = request.headers.clone();
        ensure_content_type(&mut headers, request.body.as_ref())?;
        let mut body = request.body.as_ref();
        let mut redirects = 0usize;

        loop {
            if cancel.is_cancelled() {
                return Err(HttpError::Cancelled);
            }
            let response = send_attempt(
                self,
                method.clone(),
                url.clone(),
                &headers,
                body,
                options,
                cancel,
            )
            .await?;
            let status = response.status().as_u16();
            if !options.follow_redirects || !is_redirect(status) {
                return finalize_response(response, started, cancel).await;
            }

            let Some(location) = response
                .headers()
                .get(LOCATION)
                .and_then(|value| value.to_str().ok())
                .map(str::to_string)
            else {
                return finalize_response(response, started, cancel).await;
            };
            if redirects >= options.max_redirects {
                return Err(HttpError::TooManyRedirects(options.max_redirects));
            }
            redirects += 1;

            let next_url = url.join(&location).map_err(|error| {
                HttpError::InvalidUrl(format!("invalid redirect location `{location}`: {error}"))
            })?;
            let same_origin = url.origin() == next_url.origin();
            if !same_origin {
                headers.retain(|(name, _)| {
                    let lower = name.to_ascii_lowercase();
                    if lower == "host" {
                        return false;
                    }
                    if lower == "authorization" && options.forward_authorization_header {
                        return true;
                    }
                    !matches!(
                        lower.as_str(),
                        "authorization" | "cookie" | "proxy-authorization"
                    )
                });
            }
            if status == 303 || ((status == 301 || status == 302) && method == Method::POST) {
                method = Method::GET;
                body = None;
                headers.retain(|(name, _)| {
                    !matches!(
                        name.to_ascii_lowercase().as_str(),
                        "content-type" | "content-length" | "transfer-encoding"
                    )
                });
            }
            url = next_url;
        }
    }

    fn client_for_host(&self, host: Option<&str>) -> Result<&Client, HttpError> {
        let Some(host) = host else {
            return Ok(&self.client);
        };
        let host = host.to_ascii_lowercase().trim_end_matches('.').to_string();
        let Some((domain, client)) = self
            .certified_clients
            .iter()
            .find(|(domain, _)| domain == &host)
        else {
            return Ok(&self.client);
        };
        client.as_ref().map_err(|message| HttpError::Certificate {
            path: format!("client certificate for {domain}"),
            message: message.clone(),
        })
    }
}

fn build_client(
    options: &HttpClientOptions,
    identity: Option<(Identity, bool)>,
) -> Result<Client, HttpError> {
    let mut builder = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .cookie_store(true)
        .pool_idle_timeout(Duration::from_secs(90));
    match identity {
        Some((identity, true)) => builder = builder.tls_backend_rustls().identity(identity),
        Some((identity, false)) => builder = builder.tls_backend_native().identity(identity),
        None => builder = builder.tls_backend_native(),
    }

    match options.proxy.as_ref() {
        Some(proxy) => builder = configure_proxy(builder, proxy)?,
        None => builder = builder.no_proxy(),
    }

    if let Some(ca_file) = &options.ca_file {
        let pem = std::fs::read(ca_file).map_err(|error| HttpError::Certificate {
            path: ca_file.display().to_string(),
            message: error.to_string(),
        })?;
        let certificate =
            reqwest::Certificate::from_pem(&pem).map_err(|error| HttpError::Certificate {
                path: ca_file.display().to_string(),
                message: error.to_string(),
            })?;
        builder = builder.add_root_certificate(certificate);
    }

    builder
        .build()
        .map_err(|error| HttpError::ClientBuild(error.to_string()))
}

fn load_client_identity(
    certificate: &Value,
    collection_root: Option<&Path>,
) -> Result<(Identity, bool), HttpError> {
    let kind = certificate
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            HttpError::InvalidCertificate("client certificate is missing a type".to_string())
        })?;
    let passphrase = certificate
        .get("passphrase")
        .and_then(Value::as_str)
        .unwrap_or("");
    match kind {
        "pem" => {
            let certificate_file =
                certificate_path(certificate, "certificateFilePath", collection_root)?;
            let key_path = certificate_path(certificate, "privateKeyFilePath", collection_root)?;
            let mut identity = read_certificate_file(&certificate_file)?;
            identity.push(b'\n');
            identity.extend(read_certificate_file(&key_path)?);
            let identity =
                Identity::from_pem(&identity).map_err(|error| HttpError::Certificate {
                    path: format!("{} and {}", certificate_file.display(), key_path.display()),
                    message: format!("invalid PEM client identity: {error}"),
                })?;
            Ok((identity, true))
        }
        "pkcs12" => {
            let path = certificate_path(certificate, "pkcs12FilePath", collection_root)?;
            let bytes = read_certificate_file(&path)?;
            let identity = Identity::from_pkcs12_der(&bytes, passphrase).map_err(|error| {
                HttpError::Certificate {
                    path: path.display().to_string(),
                    message: format!("invalid PKCS#12 client identity: {error}"),
                }
            })?;
            Ok((identity, false))
        }
        other => Err(HttpError::InvalidCertificate(format!(
            "unsupported client certificate type `{other}`"
        ))),
    }
}

fn certificate_path(
    certificate: &Value,
    key: &str,
    collection_root: Option<&Path>,
) -> Result<PathBuf, HttpError> {
    let value = certificate
        .get(key)
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| {
            HttpError::InvalidCertificate(format!("client certificate is missing `{key}`"))
        })?;
    let path = PathBuf::from(value);
    if path.is_absolute() {
        Ok(path)
    } else if let Some(root) = collection_root {
        Ok(root.join(path))
    } else {
        Ok(path)
    }
}

fn read_certificate_file(path: &Path) -> Result<Vec<u8>, HttpError> {
    std::fs::read(path).map_err(|error| HttpError::Certificate {
        path: path.display().to_string(),
        message: error.to_string(),
    })
}

async fn send_attempt(
    client: &HttpClient,
    method: Method,
    url: Url,
    headers: &[(String, String)],
    body: Option<&ResolvedBody>,
    options: HttpOptions,
    cancel: &CancellationToken,
) -> Result<reqwest::Response, HttpError> {
    let collection_root = client.collection_root.as_deref();
    let client = client.client_for_host(url.host_str())?;
    let mut header_map = HeaderMap::new();
    for (name, value) in headers {
        let header_name =
            HeaderName::from_bytes(name.as_bytes()).map_err(|error| HttpError::InvalidHeader {
                name: name.clone(),
                message: error.to_string(),
            })?;
        let header_value =
            HeaderValue::from_str(value).map_err(|error| HttpError::InvalidHeader {
                name: name.clone(),
                message: error.to_string(),
            })?;
        header_map.append(header_name, header_value);
    }

    let mut builder = client.request(method, url).headers(header_map);
    if let Timeout::Millis(millis) = options.timeout {
        builder = builder.timeout(Duration::from_millis(millis));
    }
    if let Some(body) = body {
        builder = match body {
            ResolvedBody::Json(body) | ResolvedBody::Text(body) => builder.body(body.clone()),
            ResolvedBody::FormUrlEncoded(pairs) => {
                let mut serializer = url::form_urlencoded::Serializer::new(String::new());
                for (name, value) in pairs {
                    serializer.append_pair(name, value);
                }
                builder.body(serializer.finish())
            }
            ResolvedBody::Multipart(parts) => {
                builder.multipart(build_multipart(parts, collection_root).await?)
            }
            ResolvedBody::File { path, .. } => {
                let path = body_file_path(path, collection_root).await?;
                let file = tokio::fs::File::open(&path)
                    .await
                    .map_err(|error| HttpError::File {
                        path: path.display().to_string(),
                        message: error.to_string(),
                    })?;
                builder.body(Body::wrap_stream(ReaderStream::new(file)))
            }
        };
    }

    let send = builder.send();
    tokio::pin!(send);
    tokio::select! {
        result = &mut send => result.map_err(HttpError::from_reqwest),
        _ = cancel.cancelled() => Err(HttpError::Cancelled),
    }
}

async fn finalize_response(
    mut response: reqwest::Response,
    started: Instant,
    cancel: &CancellationToken,
) -> Result<HttpResponse, HttpError> {
    let status = response.status().as_u16();
    let headers = response
        .headers()
        .iter()
        .map(|(name, value)| {
            (
                name.as_str().to_string(),
                String::from_utf8_lossy(value.as_bytes()).to_string(),
            )
        })
        .collect();
    let mut body = Vec::new();
    let mut truncated = false;
    loop {
        let chunk = tokio::select! {
            result = response.chunk() => result.map_err(HttpError::from_reqwest)?,
            _ = cancel.cancelled() => return Err(HttpError::Cancelled),
        };
        let Some(chunk) = chunk else {
            break;
        };
        if body.len() + chunk.len() > MAX_RESPONSE_BYTES {
            let remaining = MAX_RESPONSE_BYTES.saturating_sub(body.len());
            body.extend_from_slice(&chunk[..remaining]);
            truncated = true;
            break;
        }
        body.extend_from_slice(&chunk);
    }

    Ok(HttpResponse {
        status,
        headers,
        body,
        truncated,
        duration: started.elapsed(),
    })
}

fn ensure_content_type(
    headers: &mut Vec<(String, String)>,
    body: Option<&ResolvedBody>,
) -> Result<(), HttpError> {
    let Some(body) = body else {
        return Ok(());
    };
    if matches!(body, ResolvedBody::Multipart(_)) {
        // reqwest must generate the boundary-bearing Content-Type.
        headers.retain(|(name, _)| !name.eq_ignore_ascii_case("content-type"));
        return Ok(());
    }
    if headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("content-type"))
    {
        return Ok(());
    }
    match body {
        ResolvedBody::Json(_) => {
            headers.push((CONTENT_TYPE.to_string(), "application/json".to_string()))
        }
        ResolvedBody::Text(_) => headers.push((
            CONTENT_TYPE.to_string(),
            "text/plain; charset=utf-8".to_string(),
        )),
        ResolvedBody::File { content_type, .. } => headers.push((
            CONTENT_TYPE.to_string(),
            content_type
                .clone()
                .unwrap_or_else(|| "application/octet-stream".to_string()),
        )),
        ResolvedBody::FormUrlEncoded(_) => headers.push((
            CONTENT_TYPE.to_string(),
            "application/x-www-form-urlencoded".to_string(),
        )),
        ResolvedBody::Multipart(_) => unreachable!("multipart handled above"),
    }
    Ok(())
}

fn is_redirect(status: u16) -> bool {
    matches!(status, 301 | 302 | 303 | 307 | 308)
}

#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub truncated: bool,
    pub duration: Duration,
}

impl HttpResponse {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).to_string()
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(header_name, _)| header_name.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

async fn body_file_path(path: &Path, collection_root: Option<&Path>) -> Result<PathBuf, HttpError> {
    let Some(root) = collection_root.filter(|_| !path.is_absolute()) else {
        return Ok(path.to_path_buf());
    };
    let file_error = |message: String| HttpError::File {
        path: path.display().to_string(),
        message,
    };
    // On Windows a drive-relative or root-relative path is not absolute,
    // but joining it can discard the collection root.
    if path
        .components()
        .any(|component| matches!(component, Component::Prefix(_) | Component::RootDir))
    {
        return Err(file_error("invalid collection-relative path".to_string()));
    }
    let root = tokio::fs::canonicalize(root)
        .await
        .map_err(|error| file_error(error.to_string()))?;
    let resolved = tokio::fs::canonicalize(root.join(path))
        .await
        .map_err(|error| file_error(error.to_string()))?;
    if !resolved.starts_with(&root) {
        return Err(file_error("file is outside the collection".to_string()));
    }
    Ok(resolved)
}

async fn build_multipart(
    parts: &[MultipartPart],
    collection_root: Option<&Path>,
) -> Result<Form, HttpError> {
    let mut form = Form::new();
    for part in parts {
        let mut form_part = match &part.value {
            MultipartPartValue::Text(value) => Part::text(value.clone()),
            MultipartPartValue::File(path) => {
                let path = body_file_path(path, collection_root).await?;
                if !tokio::fs::metadata(&path)
                    .await
                    .is_ok_and(|metadata| metadata.is_file())
                {
                    return Err(HttpError::File {
                        path: path.display().to_string(),
                        message: "file does not exist".to_string(),
                    });
                }
                Part::file(&path).await.map_err(|error| HttpError::File {
                    path: path.display().to_string(),
                    message: error.to_string(),
                })?
            }
        };
        if let Some(content_type) = &part.content_type {
            form_part = form_part.mime_str(content_type).map_err(|error| {
                HttpError::Multipart(format!("invalid part content type: {error}"))
            })?;
        }
        form = form.part(part.name.clone(), form_part);
    }
    Ok(form)
}

fn append_query(url: &mut Url, query: &[(String, String)]) {
    if query.is_empty() {
        return;
    }

    let mut raw = url.query().unwrap_or_default().to_string();
    for (name, value) in query {
        if !raw.is_empty() {
            raw.push('&');
        }
        raw.push_str(&encode_component(name));
        raw.push('=');
        raw.push_str(&encode_component(value));
    }
    url.set_query(Some(&raw));
}

/// Encode a query name/value while preserving existing `%HH` escapes.
fn encode_component(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut output = String::with_capacity(input.len());
    let mut index = 0;

    while index < bytes.len() {
        let byte = bytes[index];
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            output.push(byte as char);
            index += 1;
        } else if byte == b'%'
            && index + 2 < bytes.len()
            && bytes[index + 1].is_ascii_hexdigit()
            && bytes[index + 2].is_ascii_hexdigit()
        {
            output.push('%');
            output.push(bytes[index + 1] as char);
            output.push(bytes[index + 2] as char);
            index += 3;
        } else {
            output.push('%');
            output.push_str(&format!("{byte:02X}"));
            index += 1;
        }
    }

    output
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum HttpError {
    #[error("invalid URL: {0}")]
    InvalidUrl(String),
    #[error("invalid HTTP method: {0}")]
    InvalidMethod(String),
    #[error("invalid header `{name}`: {message}")]
    InvalidHeader { name: String, message: String },
    #[error("invalid timeout: {0}")]
    InvalidTimeout(String),
    #[error("invalid HTTP setting: {0}")]
    InvalidSetting(String),
    #[error("too many redirects (limit {0})")]
    TooManyRedirects(usize),
    #[error("failed to build HTTP client: {0}")]
    ClientBuild(String),
    #[error("invalid proxy configuration: {0}")]
    InvalidProxy(String),
    #[error("unsupported proxy configuration: {0}")]
    UnsupportedProxy(String),
    #[error("failed to load certificate `{path}`: {message}")]
    Certificate { path: String, message: String },
    #[error("invalid client certificate configuration: {0}")]
    InvalidCertificate(String),
    #[error("failed to read file `{path}`: {message}")]
    File { path: String, message: String },
    #[error("multipart error: {0}")]
    Multipart(String),
    #[error("HTTP request timed out")]
    Timeout,
    #[error("HTTP request cancelled")]
    Cancelled,
    #[error("failed to connect: {0}")]
    Connect(String),
    #[error("network error: {0}")]
    Network(String),
}

impl HttpError {
    fn from_reqwest(error: reqwest::Error) -> Self {
        if error.is_timeout() {
            Self::Timeout
        } else if error.is_connect() {
            Self::Connect(error.to_string())
        } else {
            Self::Network(error.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn pem_client_identity_is_selected_for_its_domain_only() {
        let directory = tempfile::tempdir().expect("temporary directory");
        generate_pem_identity(directory.path());

        let client = HttpClient::with_options(HttpClientOptions {
            collection_root: Some(directory.path().to_path_buf()),
            client_certificates: vec![serde_json::json!({
                "domain": "api.example.test",
                "type": "pem",
                "certificateFilePath": "client-cert.pem",
                "privateKeyFilePath": "client-key.pem"
            })],
            ..HttpClientOptions::default()
        })
        .expect("build client with PEM identity");

        assert!(std::ptr::eq(
            client
                .client_for_host(Some("API.EXAMPLE.TEST."))
                .expect("certificate for matching host"),
            client.certified_clients[0]
                .1
                .as_ref()
                .expect("valid client identity")
        ));
        assert!(std::ptr::eq(
            client
                .client_for_host(Some("other.example.test"))
                .expect("default client for another host"),
            &client.client
        ));
    }

    #[test]
    fn pkcs12_client_identity_is_accepted_by_the_native_tls_backend() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let (certificate_path, key_path) = generate_pem_identity(directory.path());
        let identity_path = directory.path().join("client-identity.p12");
        let generated = Command::new("openssl")
            .args(["pkcs12", "-export", "-out"])
            .arg(&identity_path)
            .args(["-inkey"])
            .arg(&key_path)
            .args(["-in"])
            .arg(&certificate_path)
            .args(["-passout", "pass:trove-test-password"])
            .output()
            .expect("OpenSSL is available for local PKCS#12 fixture generation");
        assert!(
            generated.status.success(),
            "OpenSSL failed to generate an ephemeral PKCS#12 test identity"
        );

        let client = HttpClient::with_options(HttpClientOptions {
            collection_root: Some(directory.path().to_path_buf()),
            client_certificates: vec![serde_json::json!({
                "domain": "api.example.test",
                "type": "pkcs12",
                "pkcs12FilePath": "client-identity.p12",
                "passphrase": "trove-test-password"
            })],
            ..HttpClientOptions::default()
        })
        .expect("build client with PKCS#12 identity");

        assert!(std::ptr::eq(
            client
                .client_for_host(Some("api.example.test"))
                .expect("certificate for matching host"),
            client.certified_clients[0]
                .1
                .as_ref()
                .expect("valid client identity")
        ));
    }

    #[test]
    fn missing_mtls_files_fail_only_requests_for_the_configured_domain() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let client = HttpClient::with_options(HttpClientOptions {
            collection_root: Some(directory.path().to_path_buf()),
            client_certificates: vec![serde_json::json!({
                "domain": "api.example.test",
                "type": "pem",
                "certificateFilePath": "missing-cert.pem",
                "privateKeyFilePath": "missing-key.pem"
            })],
            ..HttpClientOptions::default()
        })
        .expect("an unrelated certificate should not disable the workspace client");

        assert!(matches!(
            client.client_for_host(Some("api.example.test")),
            Err(HttpError::Certificate { path, .. }) if path.contains("api.example.test")
        ));
        assert!(client.client_for_host(Some("other.example.test")).is_ok());
    }

    fn generate_pem_identity(directory: &Path) -> (PathBuf, PathBuf) {
        let certificate_path = directory.join("client-cert.pem");
        let key_path = directory.join("client-key.pem");
        let generated = Command::new("openssl")
            .args(["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout"])
            .arg(&key_path)
            .args(["-out"])
            .arg(&certificate_path)
            .args(["-subj", "/CN=api.example.test", "-days", "1", "-sha256"])
            .output()
            .expect("OpenSSL is available for local certificate fixture generation");
        assert!(
            generated.status.success(),
            "OpenSSL failed to generate an ephemeral test identity"
        );
        (certificate_path, key_path)
    }
}
