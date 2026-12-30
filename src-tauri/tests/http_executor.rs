use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use rust_api_client_lib::draft::{
    MultipartPart, MultipartPartValue, ResolvedBody, ResolvedRequest,
};
use rust_api_client_lib::http::{HttpClient, HttpClientOptions, HttpError, HttpOptions, Timeout};
use serde_json::{Value, json};
use std::convert::Infallible;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

async fn echo(request: Request<Incoming>) -> Result<Response<Full<Bytes>>, Infallible> {
    let method = request.method().to_string();
    let uri = request.uri().clone();

    if uri.path() == "/slow" {
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    if uri.path() == "/redirect" {
        return Ok(Response::builder()
            .status(302)
            .header("Location", "/echo")
            .body(Full::new(Bytes::new()))
            .expect("redirect response"));
    }
    if uri.path() == "/redirect-cross" {
        let target = url::form_urlencoded::parse(uri.query().unwrap_or_default().as_bytes())
            .find(|(key, _)| key == "to")
            .map(|(_, value)| value.to_string())
            .unwrap_or_else(|| "/echo".to_string());
        return Ok(Response::builder()
            .status(302)
            .header("Location", target)
            .body(Full::new(Bytes::new()))
            .expect("cross redirect response"));
    }
    if uri.path() == "/loop" {
        return Ok(Response::builder()
            .status(302)
            .header("Location", "/loop")
            .body(Full::new(Bytes::new()))
            .expect("loop response"));
    }
    if uri.path() == "/set-cookie" {
        return Ok(Response::builder()
            .status(200)
            .header("content-type", "application/json")
            .header("set-cookie", "session=abc; Path=/")
            .body(Full::new(Bytes::from_static(b"{\"ok\":true}")))
            .expect("cookie response"));
    }

    let headers: Vec<(String, String)> = request
        .headers()
        .iter()
        .map(|(name, value)| {
            (
                name.as_str().to_string(),
                String::from_utf8_lossy(value.as_bytes()).to_string(),
            )
        })
        .collect();
    let body = request
        .into_body()
        .collect()
        .await
        .map(|collected| collected.to_bytes())
        .unwrap_or_default();

    let payload = json!({
        "method": method,
        "path": uri.path(),
        "query": uri.query().unwrap_or_default(),
        "headers": headers,
        "body": String::from_utf8_lossy(&body),
    });
    let status = if uri.path() == "/status/404" {
        404
    } else {
        200
    };

    Ok(Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .body(Full::new(Bytes::from(
            serde_json::to_vec(&payload).expect("serialize echo"),
        )))
        .expect("echo response"))
}

async fn spawn_server() -> (String, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind test server");
    let address = listener.local_addr().expect("server address");
    let handle = tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let service = service_fn(echo);
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(TokioIo::new(stream), service)
                    .await;
            });
        }
    });
    (format!("http://{address}"), handle)
}

fn json_request(base: &str) -> ResolvedRequest {
    ResolvedRequest {
        method: "POST".to_string(),
        url: format!("{base}/a%20b"),
        query: vec![
            ("q".to_string(), "%41".to_string()),
            ("q".to_string(), "A".to_string()),
            ("empty".to_string(), String::new()),
        ],
        headers: vec![
            ("X-Test".to_string(), "1".to_string()),
            ("X-Test".to_string(), "2".to_string()),
            ("X-Empty".to_string(), String::new()),
        ],
        body: Some(ResolvedBody::Json("{\"a\":1}".to_string())),
    }
}

fn echo_from(response: &rust_api_client_lib::http::HttpResponse) -> Value {
    serde_json::from_slice(&response.body).expect("echo JSON")
}

fn header_pairs(echo: &Value) -> Vec<(String, String)> {
    echo["headers"]
        .as_array()
        .expect("echo headers")
        .iter()
        .map(|pair| {
            (
                pair[0].as_str().expect("header name").to_string(),
                pair[1].as_str().expect("header value").to_string(),
            )
        })
        .collect()
}

#[tokio::test]
async fn sends_method_query_duplicate_headers_and_json_body() {
    let (base, _server) = spawn_server().await;
    let client = HttpClient::new().expect("client");
    let response = client
        .execute(&json_request(&base), HttpOptions::default())
        .await
        .expect("execute request");

    assert_eq!(response.status, 200);
    let echo = echo_from(&response);
    assert_eq!(echo["method"], "POST");
    assert_eq!(echo["path"], "/a%20b");
    assert_eq!(echo["query"], "q=%41&q=A&empty=");
    assert_eq!(echo["body"], "{\"a\":1}");

    let headers = header_pairs(&echo);
    assert!(headers.contains(&("x-test".to_string(), "1".to_string())));
    assert!(headers.contains(&("x-test".to_string(), "2".to_string())));
    assert!(headers.contains(&("x-empty".to_string(), String::new())));
    assert!(headers.contains(&("content-type".to_string(), "application/json".to_string())));

    assert_eq!(response.header("Content-Type"), Some("application/json"));
    assert!(response.duration >= Duration::ZERO);
}

#[tokio::test]
async fn supports_common_http_methods() {
    let (base, _server) = spawn_server().await;
    let client = HttpClient::new().expect("client");

    for method in ["GET", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"] {
        let request = ResolvedRequest {
            method: method.to_string(),
            url: format!("{base}/method"),
            query: Vec::new(),
            headers: Vec::new(),
            body: None,
        };
        let response = client
            .execute(&request, HttpOptions::default())
            .await
            .unwrap_or_else(|error| panic!("{method} failed: {error}"));
        assert_eq!(echo_from(&response)["method"], method);
    }

    let request = ResolvedRequest {
        method: "HEAD".to_string(),
        url: format!("{base}/method"),
        query: Vec::new(),
        headers: Vec::new(),
        body: None,
    };
    let response = client
        .execute(&request, HttpOptions::default())
        .await
        .expect("HEAD request");
    assert_eq!(response.status, 200);
    assert!(response.body.is_empty());
}

#[tokio::test]
async fn sends_relative_file_bodies_from_collection_root() {
    let (base, _server) = spawn_server().await;
    let directory = tempfile::tempdir().expect("tempdir");
    let root = directory.path().join("请求 集合");
    let assets = root.join("资源 文件");
    std::fs::create_dir_all(&assets).expect("create assets");
    std::fs::write(assets.join("upload.txt"), "collection content").expect("write file");
    let client = HttpClient::with_options(HttpClientOptions {
        collection_root: Some(root),
        ..HttpClientOptions::default()
    })
    .expect("client");
    let path = std::path::PathBuf::from("资源 文件").join("upload.txt");
    let mut request = ResolvedRequest {
        method: "POST".to_string(),
        url: format!("{base}/file"),
        query: Vec::new(),
        headers: Vec::new(),
        body: Some(ResolvedBody::File {
            path: path.clone(),
            content_type: None,
        }),
    };
    let response = client
        .execute(&request, HttpOptions::default())
        .await
        .expect("relative file request");
    assert_eq!(echo_from(&response)["body"], "collection content");

    request.body = Some(ResolvedBody::Multipart(vec![MultipartPart {
        name: "upload".to_string(),
        value: MultipartPartValue::File(path),
        content_type: None,
    }]));
    let response = client
        .execute(&request, HttpOptions::default())
        .await
        .expect("relative multipart request");
    let echo = echo_from(&response);
    let body = echo["body"].as_str().expect("multipart body");
    assert!(body.contains("filename=\"upload.txt\""));
    assert!(body.contains("collection content"));
}

#[tokio::test]
async fn collection_relative_files_cannot_escape_the_collection() {
    let (base, _server) = spawn_server().await;
    let directory = tempfile::tempdir().expect("tempdir");
    let root = directory.path().join("collection");
    std::fs::create_dir(&root).expect("create collection");
    let outside = directory.path().join("outside.txt");
    std::fs::write(&outside, "outside content").expect("write outside file");
    let client = HttpClient::with_options(HttpClientOptions {
        collection_root: Some(root.clone()),
        ..HttpClientOptions::default()
    })
    .expect("client");
    let mut request = ResolvedRequest {
        method: "POST".to_string(),
        url: format!("{base}/file"),
        query: Vec::new(),
        headers: Vec::new(),
        body: None,
    };
    let escaping_paths = vec![std::path::PathBuf::from("../outside.txt")];
    #[cfg(unix)]
    let escaping_paths = {
        let mut escaping_paths = escaping_paths;
        std::os::unix::fs::symlink(&outside, root.join("link.txt")).expect("create symlink");
        escaping_paths.push(std::path::PathBuf::from("link.txt"));
        escaping_paths
    };
    for path in escaping_paths {
        for body in [
            ResolvedBody::File {
                path: path.clone(),
                content_type: None,
            },
            ResolvedBody::Multipart(vec![MultipartPart {
                name: "upload".to_string(),
                value: MultipartPartValue::File(path),
                content_type: None,
            }]),
        ] {
            request.body = Some(body);
            assert!(matches!(
                client.execute(&request, HttpOptions::default()).await,
                Err(HttpError::File { .. })
            ));
        }
    }

    // Explicit absolute file paths remain supported.
    request.body = Some(ResolvedBody::File {
        path: outside,
        content_type: None,
    });
    let response = client
        .execute(&request, HttpOptions::default())
        .await
        .expect("absolute file request");
    assert_eq!(echo_from(&response)["body"], "outside content");
}

#[tokio::test]
async fn sends_form_multipart_and_file_bodies() {
    let (base, _server) = spawn_server().await;
    let client = HttpClient::new().expect("client");

    let form_request = ResolvedRequest {
        method: "POST".to_string(),
        url: format!("{base}/form"),
        query: Vec::new(),
        headers: Vec::new(),
        body: Some(ResolvedBody::FormUrlEncoded(vec![
            ("a".to_string(), "1".to_string()),
            ("a".to_string(), "2".to_string()),
            ("space".to_string(), "a b".to_string()),
        ])),
    };
    let response = client
        .execute(&form_request, HttpOptions::default())
        .await
        .expect("form request");
    let echo = echo_from(&response);
    assert_eq!(echo["body"], "a=1&a=2&space=a+b");
    assert!(header_pairs(&echo).contains(&(
        "content-type".to_string(),
        "application/x-www-form-urlencoded".to_string()
    )));

    let dir = tempfile::tempdir().expect("tempdir");
    let file_path = dir.path().join("upload.txt");
    std::fs::write(&file_path, "file-content").expect("write file");
    let multipart_request = ResolvedRequest {
        method: "POST".to_string(),
        url: format!("{base}/multipart"),
        query: Vec::new(),
        headers: vec![(
            "Content-Type".to_string(),
            "multipart/form-data".to_string(),
        )],
        body: Some(ResolvedBody::Multipart(vec![
            MultipartPart {
                name: "field".to_string(),
                value: MultipartPartValue::Text("secret".to_string()),
                content_type: None,
            },
            MultipartPart {
                name: "upload".to_string(),
                value: MultipartPartValue::File(file_path.clone()),
                content_type: Some("text/plain".to_string()),
            },
        ])),
    };
    let response = client
        .execute(&multipart_request, HttpOptions::default())
        .await
        .expect("multipart request");
    let echo = echo_from(&response);
    let body = echo["body"].as_str().expect("multipart body");
    assert!(body.contains("name=\"field\""));
    assert!(body.contains("secret"));
    assert!(body.contains("filename=\"upload.txt\""));
    assert!(body.contains("file-content"));
    let content_type = header_pairs(&echo)
        .into_iter()
        .find(|(name, _)| name == "content-type")
        .map(|(_, value)| value)
        .expect("content type");
    assert!(content_type.starts_with("multipart/form-data; boundary="));
    assert_eq!(
        header_pairs(&echo)
            .iter()
            .filter(|(name, _)| name == "content-type")
            .count(),
        1,
        "multipart must not send a second caller-supplied content type"
    );

    let file_request = ResolvedRequest {
        method: "POST".to_string(),
        url: format!("{base}/file"),
        query: Vec::new(),
        headers: Vec::new(),
        body: Some(ResolvedBody::File {
            path: file_path,
            content_type: None,
        }),
    };
    let response = client
        .execute(&file_request, HttpOptions::default())
        .await
        .expect("file request");
    let echo = echo_from(&response);
    assert_eq!(echo["body"], "file-content");
    assert!(header_pairs(&echo).contains(&(
        "content-type".to_string(),
        "application/octet-stream".to_string()
    )));

    let missing = ResolvedRequest {
        method: "POST".to_string(),
        url: format!("{base}/file"),
        query: Vec::new(),
        headers: Vec::new(),
        body: Some(ResolvedBody::File {
            path: dir.path().join("missing.bin"),
            content_type: None,
        }),
    };
    assert!(matches!(
        client
            .execute(&missing, HttpOptions::default())
            .await
            .unwrap_err(),
        HttpError::File { .. }
    ));
}

#[tokio::test]
async fn text_body_sets_text_content_type_and_respects_explicit_one() {
    let (base, _server) = spawn_server().await;
    let client = HttpClient::new().expect("client");

    let text_request = ResolvedRequest {
        method: "POST".to_string(),
        url: format!("{base}/text"),
        query: Vec::new(),
        headers: Vec::new(),
        body: Some(ResolvedBody::Text("hello".to_string())),
    };
    let response = client
        .execute(&text_request, HttpOptions::default())
        .await
        .expect("execute text");
    let echo = echo_from(&response);
    assert_eq!(echo["body"], "hello");
    assert!(header_pairs(&echo).contains(&(
        "content-type".to_string(),
        "text/plain; charset=utf-8".to_string()
    )));

    let explicit_request = ResolvedRequest {
        headers: vec![(
            "Content-Type".to_string(),
            "application/x-custom".to_string(),
        )],
        ..text_request
    };
    let response = client
        .execute(&explicit_request, HttpOptions::default())
        .await
        .expect("execute explicit content type");
    let echo = echo_from(&response);
    let headers = header_pairs(&echo);
    assert!(headers.contains(&(
        "content-type".to_string(),
        "application/x-custom".to_string()
    )));
    assert!(!headers.contains(&(
        "content-type".to_string(),
        "text/plain; charset=utf-8".to_string()
    )));
}

#[tokio::test]
async fn non_2xx_is_returned_as_a_response() {
    let (base, _server) = spawn_server().await;
    let client = HttpClient::new().expect("client");
    let request = ResolvedRequest {
        method: "GET".to_string(),
        url: format!("{base}/status/404"),
        query: Vec::new(),
        headers: Vec::new(),
        body: None,
    };

    let response = client
        .execute(&request, HttpOptions::default())
        .await
        .expect("execute 404");
    assert_eq!(response.status, 404);
    assert_eq!(echo_from(&response)["path"], "/status/404");
}

#[tokio::test]
async fn timeout_and_no_timeout_affect_slow_requests() {
    let (base, _server) = spawn_server().await;
    let client = HttpClient::new().expect("client");
    let request = ResolvedRequest {
        method: "GET".to_string(),
        url: format!("{base}/slow"),
        query: Vec::new(),
        headers: Vec::new(),
        body: None,
    };

    let error = client
        .execute(
            &request,
            HttpOptions {
                timeout: Timeout::Millis(50),
                ..HttpOptions::default()
            },
        )
        .await
        .expect_err("request should time out");
    assert_eq!(error, HttpError::Timeout);

    let response = client
        .execute(
            &request,
            HttpOptions {
                timeout: Timeout::None,
                ..HttpOptions::default()
            },
        )
        .await
        .expect("no total timeout");
    assert_eq!(response.status, 200);
}

#[tokio::test]
async fn connection_failure_is_classified() {
    let client = HttpClient::new().expect("client");
    let request = ResolvedRequest {
        method: "GET".to_string(),
        url: "http://127.0.0.1:1/unreachable".to_string(),
        query: Vec::new(),
        headers: Vec::new(),
        body: None,
    };

    let error = client
        .execute(&request, HttpOptions::default())
        .await
        .expect_err("connection should fail");
    assert!(matches!(
        error,
        HttpError::Connect(_) | HttpError::Network(_)
    ));
}

#[tokio::test]
async fn invalid_url_method_and_header_are_explicit_errors() {
    let (base, _server) = spawn_server().await;
    let client = HttpClient::new().expect("client");

    let invalid_url = ResolvedRequest {
        method: "GET".to_string(),
        url: "not a url".to_string(),
        query: Vec::new(),
        headers: Vec::new(),
        body: None,
    };
    assert!(matches!(
        client
            .execute(&invalid_url, HttpOptions::default())
            .await
            .unwrap_err(),
        HttpError::InvalidUrl(_)
    ));

    let invalid_method = ResolvedRequest {
        method: "BAD METHOD".to_string(),
        url: base.clone(),
        query: Vec::new(),
        headers: Vec::new(),
        body: None,
    };
    assert!(matches!(
        client
            .execute(&invalid_method, HttpOptions::default())
            .await
            .unwrap_err(),
        HttpError::InvalidMethod(_)
    ));

    let invalid_header = ResolvedRequest {
        method: "GET".to_string(),
        url: base,
        query: Vec::new(),
        headers: vec![("Bad Header".to_string(), "value".to_string())],
        body: None,
    };
    assert!(matches!(
        client
            .execute(&invalid_header, HttpOptions::default())
            .await
            .unwrap_err(),
        HttpError::InvalidHeader { .. }
    ));
}

#[tokio::test]
async fn redirects_are_followed_by_default() {
    let (base, _server) = spawn_server().await;
    let client = HttpClient::new().expect("client");
    let request = ResolvedRequest {
        method: "GET".to_string(),
        url: format!("{base}/redirect"),
        query: Vec::new(),
        headers: Vec::new(),
        body: None,
    };

    let response = client
        .execute(&request, HttpOptions::default())
        .await
        .expect("execute redirect");
    assert_eq!(response.status, 200);
    assert_eq!(echo_from(&response)["path"], "/echo");
}

#[tokio::test]
async fn redirect_following_can_be_disabled() {
    let (base, _server) = spawn_server().await;
    let client = HttpClient::new().expect("client");
    let request = ResolvedRequest {
        method: "GET".to_string(),
        url: format!("{base}/redirect"),
        query: Vec::new(),
        headers: Vec::new(),
        body: None,
    };

    let response = client
        .execute(
            &request,
            HttpOptions {
                follow_redirects: false,
                ..HttpOptions::default()
            },
        )
        .await
        .expect("execute redirect");
    assert_eq!(response.status, 302);
    assert_eq!(response.header("Location"), Some("/echo"));
}

#[tokio::test]
async fn same_origin_redirect_keeps_authorization() {
    let (base, _server) = spawn_server().await;
    let client = HttpClient::new().expect("client");
    let request = ResolvedRequest {
        method: "GET".to_string(),
        url: format!("{base}/redirect"),
        query: Vec::new(),
        headers: vec![("Authorization".to_string(), "Bearer same".to_string())],
        body: None,
    };

    let response = client
        .execute(&request, HttpOptions::default())
        .await
        .expect("execute redirect");
    let echo = echo_from(&response);
    assert!(
        header_pairs(&echo).contains(&("authorization".to_string(), "Bearer same".to_string()))
    );
}

#[tokio::test]
async fn cross_origin_redirect_strips_credentials() {
    let (first, _server) = spawn_server().await;
    let (second, _server) = spawn_server().await;
    let client = HttpClient::new().expect("client");
    let target = format!("{second}/echo");
    let query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("to", &target)
        .finish();
    let request = ResolvedRequest {
        method: "GET".to_string(),
        url: format!("{first}/redirect-cross?{query}"),
        query: Vec::new(),
        headers: vec![
            ("Authorization".to_string(), "Bearer secret".to_string()),
            ("Cookie".to_string(), "manual=1".to_string()),
            ("X-Test".to_string(), "keep".to_string()),
        ],
        body: None,
    };

    let response = client
        .execute(&request, HttpOptions::default())
        .await
        .expect("execute cross redirect");
    let headers = header_pairs(&echo_from(&response));
    assert!(!headers.iter().any(|(name, _)| name == "authorization"));
    assert!(!headers.iter().any(|(name, _)| name == "cookie"));
    assert!(headers.contains(&("x-test".to_string(), "keep".to_string())));
}

#[tokio::test]
async fn cross_origin_forward_authorization_only_keeps_authorization() {
    let (first, _server) = spawn_server().await;
    let (second, _server) = spawn_server().await;
    let client = HttpClient::new().expect("client");
    let target = format!("{second}/echo");
    let query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("to", &target)
        .finish();
    let request = ResolvedRequest {
        method: "GET".to_string(),
        url: format!("{first}/redirect-cross?{query}"),
        query: Vec::new(),
        headers: vec![
            ("Authorization".to_string(), "Bearer forwarded".to_string()),
            ("Cookie".to_string(), "manual=1".to_string()),
        ],
        body: None,
    };

    let response = client
        .execute(
            &request,
            HttpOptions {
                forward_authorization_header: true,
                ..HttpOptions::default()
            },
        )
        .await
        .expect("execute cross redirect");
    let headers = header_pairs(&echo_from(&response));
    assert!(headers.contains(&("authorization".to_string(), "Bearer forwarded".to_string())));
    assert!(!headers.iter().any(|(name, _)| name == "cookie"));
}

#[tokio::test]
async fn redirect_limit_is_enforced() {
    let (base, _server) = spawn_server().await;
    let client = HttpClient::new().expect("client");
    let request = ResolvedRequest {
        method: "GET".to_string(),
        url: format!("{base}/loop"),
        query: Vec::new(),
        headers: Vec::new(),
        body: None,
    };

    let error = client
        .execute(
            &request,
            HttpOptions {
                max_redirects: 2,
                ..HttpOptions::default()
            },
        )
        .await
        .unwrap_err();
    assert_eq!(error, HttpError::TooManyRedirects(2));
}

#[tokio::test]
async fn cookies_are_kept_per_client() {
    let (base, _server) = spawn_server().await;
    let client = HttpClient::new().expect("client");
    let set_cookie = ResolvedRequest {
        method: "GET".to_string(),
        url: format!("{base}/set-cookie"),
        query: Vec::new(),
        headers: Vec::new(),
        body: None,
    };
    client
        .execute(&set_cookie, HttpOptions::default())
        .await
        .expect("set cookie");

    let echo_request = ResolvedRequest {
        method: "GET".to_string(),
        url: format!("{base}/echo"),
        query: Vec::new(),
        headers: Vec::new(),
        body: None,
    };
    let response = client
        .execute(&echo_request, HttpOptions::default())
        .await
        .expect("echo with cookie");
    let headers = header_pairs(&echo_from(&response));
    let cookie = headers
        .iter()
        .find(|(name, _)| name == "cookie")
        .map(|(_, value)| value.as_str())
        .unwrap_or_default();
    assert!(cookie.contains("session=abc"), "cookie was {cookie}");

    let other_client = HttpClient::new().expect("other client");
    let response = other_client
        .execute(&echo_request, HttpOptions::default())
        .await
        .expect("other echo");
    let headers = header_pairs(&echo_from(&response));
    assert!(!headers.iter().any(|(name, _)| name == "cookie"));
}

#[tokio::test]
async fn proxy_configuration_routes_requests_through_the_proxy() {
    let (proxy_base, _server) = spawn_server().await;
    let proxy_url = url::Url::parse(&proxy_base).expect("proxy URL");
    let hostname = proxy_url.host_str().expect("proxy host");
    let port = proxy_url.port().expect("proxy port");
    let client = HttpClient::with_proxy(Some(json!({
        "config": {
            "protocol": "http",
            "hostname": hostname,
            "port": port,
            "auth": {
                "username": "user",
                "password": "pass"
            }
        }
    })))
    .expect("proxy client");

    let request = ResolvedRequest {
        method: "GET".to_string(),
        url: "http://example.invalid/proxied".to_string(),
        query: Vec::new(),
        headers: Vec::new(),
        body: None,
    };
    let response = client
        .execute(&request, HttpOptions::default())
        .await
        .expect("proxied request");
    let echo = echo_from(&response);
    assert_eq!(echo["path"], "/proxied");
    let headers = header_pairs(&echo);
    assert!(
        headers
            .iter()
            .any(|(name, _)| name == "proxy-authorization")
    );

    assert!(
        HttpClient::with_proxy(Some(json!({"inherit": true}))).is_ok(),
        "system proxy inheritance should build a client"
    );

    let missing_ca = HttpClient::with_options(HttpClientOptions {
        proxy: None,
        ca_file: Some("/definitely/missing/ca.pem".into()),
        ..HttpClientOptions::default()
    });
    assert!(matches!(missing_ca, Err(HttpError::Certificate { .. })));
}

#[test]
fn timeout_settings_fall_through_request_then_collection_then_default() {
    let default = HttpOptions::from_settings(None, None).expect("default");
    assert_eq!(default.timeout, Timeout::Millis(30_000));

    let request = json!({"timeout": 50});
    assert_eq!(
        HttpOptions::from_settings(Some(&request), None)
            .expect("request timeout")
            .timeout,
        Timeout::Millis(50)
    );

    let inherit = json!({"timeout": "inherit"});
    let collection = json!({"http": {"timeout": 200}});
    assert_eq!(
        HttpOptions::from_settings(Some(&inherit), Some(&collection))
            .expect("inherited timeout")
            .timeout,
        Timeout::Millis(200)
    );

    let direct_collection = json!({"timeout": 250, "maxRedirects": 4});
    assert_eq!(
        HttpOptions::from_settings(Some(&inherit), Some(&direct_collection))
            .expect("direct collection timeout")
            .timeout,
        Timeout::Millis(250)
    );
    assert_eq!(
        HttpOptions::from_settings(Some(&inherit), Some(&direct_collection))
            .expect("direct collection redirects")
            .max_redirects,
        4
    );

    let zero = json!({"timeout": 0});
    assert_eq!(
        HttpOptions::from_settings(Some(&zero), None)
            .expect("zero timeout")
            .timeout,
        Timeout::None
    );

    let invalid = json!({"timeout": -1});
    assert!(matches!(
        HttpOptions::from_settings(Some(&invalid), None),
        Err(HttpError::InvalidTimeout(_))
    ));

    let redirects = json!({
        "followRedirects": false,
        "maxRedirects": 2,
        "forwardAuthorizationHeader": true
    });
    let options = HttpOptions::from_settings(Some(&redirects), None).expect("redirect settings");
    assert!(!options.follow_redirects);
    assert_eq!(options.max_redirects, 2);
    assert!(options.forward_authorization_header);

    let inherited = json!({
        "followRedirects": "inherit",
        "maxRedirects": "inherit",
        "forwardAuthorizationHeader": "inherit"
    });
    let collection = json!({
        "http": {
            "followRedirects": false,
            "maxRedirects": 3,
            "forwardAuthorizationHeader": true
        }
    });
    let options =
        HttpOptions::from_settings(Some(&inherited), Some(&collection)).expect("inherited");
    assert!(!options.follow_redirects);
    assert_eq!(options.max_redirects, 3);
    assert!(options.forward_authorization_header);

    let invalid_redirects = json!({"maxRedirects": -1});
    assert!(matches!(
        HttpOptions::from_settings(Some(&invalid_redirects), None),
        Err(HttpError::InvalidSetting(_))
    ));
}
