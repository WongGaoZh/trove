use rust_api_client_lib::collection::{Script, ScriptStage};
use rust_api_client_lib::script::{
    ScriptErrorKind, ScriptLogLevel, ScriptOptions, ScriptOrigin, ScriptPhase, run_phase,
};
use rust_api_client_lib::variables::VariableContext;
use serde_json::json;
use std::time::Duration;

fn script(stage: ScriptStage, code: &str) -> Script {
    Script {
        stage,
        code: code.to_string(),
    }
}

#[test]
fn runs_scripts_logs_and_updates_variables() {
    let mut context = VariableContext::default();
    context.set_env_file_var("token", json!("old"));

    let collection = vec![script(
        ScriptStage::BeforeRequest,
        r#"
        console.log("collection", 1);
        bru.setVar("fromCollection", bru.getEnvVar("token"));
        "#,
    )];
    let request = vec![script(
        ScriptStage::BeforeRequest,
        r#"
        console.warn(bru.interpolate("token={{token}}"));
        bru.setEnvVar("token", "new");
        bru.setVar("local", 42);
        console.info(bru.getVar("local"));
        "#,
    )];

    let outcome = run_phase(
        &collection,
        &request,
        ScriptPhase::Before,
        context,
        ScriptOptions::default(),
    )
    .expect("scripts run");

    assert_eq!(outcome.variables.get_env_var("token"), Some(&json!("new")));
    assert_eq!(
        outcome.variables.get_request_var("local"),
        Some(&json!("42"))
    );
    assert_eq!(
        outcome.variables.get_request_var("fromCollection"),
        Some(&json!("old"))
    );
    assert_eq!(outcome.logs.len(), 3);
    assert_eq!(outcome.logs[0].level, ScriptLogLevel::Log);
    assert_eq!(outcome.logs[0].message, "collection 1");
    assert_eq!(outcome.logs[1].level, ScriptLogLevel::Warn);
    assert_eq!(outcome.logs[1].message, "token=old");
    assert_eq!(outcome.logs[2].level, ScriptLogLevel::Info);
    assert_eq!(outcome.logs[2].message, "42");
}

#[test]
fn runs_collection_then_request_scripts_for_each_phase() {
    let context = VariableContext::default();
    let before_collection = vec![script(
        ScriptStage::BeforeRequest,
        "console.log('collection before')",
    )];
    let before_request = vec![script(
        ScriptStage::BeforeRequest,
        "console.log('request before')",
    )];

    let outcome = run_phase(
        &before_collection,
        &before_request,
        ScriptPhase::Before,
        context,
        ScriptOptions::default(),
    )
    .expect("before scripts");
    let messages: Vec<_> = outcome
        .logs
        .iter()
        .map(|log| log.message.as_str())
        .collect();
    assert_eq!(messages, vec!["collection before", "request before"]);

    let after_collection = vec![script(
        ScriptStage::AfterResponse,
        "console.log('collection after')",
    )];
    let after_request = vec![script(
        ScriptStage::AfterResponse,
        "console.log('request after')",
    )];
    let outcome = run_phase(
        &after_collection,
        &after_request,
        ScriptPhase::After,
        outcome.variables,
        ScriptOptions::default(),
    )
    .expect("after scripts");
    let messages: Vec<_> = outcome
        .logs
        .iter()
        .map(|log| log.message.as_str())
        .collect();
    assert_eq!(messages, vec!["request after", "collection after"]);
}

#[test]
fn script_failure_stops_later_scripts_and_reports_the_stage() {
    let collection = vec![script(
        ScriptStage::BeforeRequest,
        "throw new Error('boom')",
    )];
    let request = vec![script(
        ScriptStage::BeforeRequest,
        "console.log('request ran')",
    )];

    let failure = run_phase(
        &collection,
        &request,
        ScriptPhase::Before,
        VariableContext::default(),
        ScriptOptions::default(),
    )
    .expect_err("script throws");

    assert_eq!(failure.phase, ScriptPhase::Before);
    assert_eq!(failure.origin, ScriptOrigin::Collection);
    assert_eq!(failure.index, 0);
    assert_eq!(failure.kind, ScriptErrorKind::Exception);
    assert!(failure.message.contains("boom"));
    assert!(failure.outcome.logs.is_empty());
}

#[test]
fn budget_interrupts_infinite_loops_and_stops_later_variable_writes() {
    let collection = vec![script(
        ScriptStage::BeforeRequest,
        r#"
        bru.setVar("before", "yes");
        while (true) {}
        bru.setVar("after", "no");
        "#,
    )];

    let failure = run_phase(
        &collection,
        &[],
        ScriptPhase::Before,
        VariableContext::default(),
        ScriptOptions {
            budget: Duration::from_millis(100),
            ..ScriptOptions::default()
        },
    )
    .expect_err("infinite loop must be interrupted");

    assert_eq!(failure.kind, ScriptErrorKind::Timeout);
    assert_eq!(
        failure.outcome.variables.get_request_var("before"),
        Some(&json!("yes"))
    );
    assert_eq!(failure.outcome.variables.get_request_var("after"), None);
}

#[test]
fn memory_limit_is_enforced() {
    let collection = vec![script(
        ScriptStage::BeforeRequest,
        "const data = new Array(10_000_000).fill(0);",
    )];

    let failure = run_phase(
        &collection,
        &[],
        ScriptPhase::Before,
        VariableContext::default(),
        ScriptOptions {
            memory_limit_bytes: 4 * 1024 * 1024,
            ..ScriptOptions::default()
        },
    )
    .expect_err("allocation must fail");

    assert_eq!(failure.kind, ScriptErrorKind::Memory);
    assert!(failure.message.to_lowercase().contains("memory"));
}

#[test]
fn request_variables_are_isolated_between_runs() {
    let first = vec![script(
        ScriptStage::BeforeRequest,
        "bru.setVar('shared', 'first')",
    )];
    let outcome = run_phase(
        &first,
        &[],
        ScriptPhase::Before,
        VariableContext::default(),
        ScriptOptions::default(),
    )
    .expect("first run");
    assert_eq!(
        outcome.variables.get_request_var("shared"),
        Some(&json!("first"))
    );

    let second = vec![script(
        ScriptStage::BeforeRequest,
        "console.log(String(bru.getVar('shared')))",
    )];
    let outcome = run_phase(
        &second,
        &[],
        ScriptPhase::Before,
        VariableContext::default(),
        ScriptOptions::default(),
    )
    .expect("second run");
    assert_eq!(outcome.logs[0].message, "undefined");
    assert_eq!(outcome.variables.get_request_var("shared"), None);
}

#[test]
fn default_budget_and_memory_limits_match_the_design() {
    let options = ScriptOptions::default();
    assert_eq!(options.budget, Duration::from_secs(5));
    assert_eq!(options.memory_limit_bytes, 32 * 1024 * 1024);
}

struct CompatibilityHost {
    headers: std::sync::Arc<std::sync::Mutex<Vec<(String, String)>>>,
}

impl rust_api_client_lib::script::ScriptHost for CompatibilityHost {
    fn request_url(&self) -> String {
        "http://example.test/requests/1".to_string()
    }

    fn request_headers(&self) -> Vec<(String, String)> {
        self.headers.lock().unwrap().clone()
    }

    fn set_request_header(&self, name: &str, value: &str) -> Result<(), String> {
        let mut headers = self.headers.lock().unwrap();
        if let Some(header) = headers
            .iter_mut()
            .find(|(candidate, _)| candidate.eq_ignore_ascii_case(name))
        {
            header.1 = value.to_string();
        } else {
            headers.push((name.to_string(), value.to_string()));
        }
        Ok(())
    }

    fn environment_name(&self) -> String {
        "03-staging".to_string()
    }

    fn run_request(
        &self,
        _path: &str,
    ) -> Result<rust_api_client_lib::script::ScriptResponse, String> {
        Ok(rust_api_client_lib::script::ScriptResponse {
            status: 302,
            headers: vec![(
                "location".to_string(),
                "/callback?code=fake-code".to_string(),
            )],
            body: Vec::new(),
            json: false,
            truncated: false,
        })
    }
}

#[test]
fn bruno_compatibility_helpers_cover_console_headers_and_env_name() {
    let headers = std::sync::Arc::new(std::sync::Mutex::new(vec![(
        "x-jwt-token".to_string(),
        "abc".to_string(),
    )]));
    let request = vec![script(
        ScriptStage::BeforeRequest,
        r#"
        let seen = "";
        req.headerList.each(header => {
            if (header.key.toLowerCase() === "x-jwt-token") seen = header.name + "=" + header.value;
        });
        const headers = req.getHeaders();
        console.debug("seen", seen);
        req.setHeader("x-added", "1");
        bru.setVar("headerObject", headers["x-jwt-token"]);
        bru.setVar("envName", bru.getEnvName());
        bru.setVar("url", req.getUrl().toString());
        "#,
    )];
    let variables = std::sync::Arc::new(std::sync::Mutex::new(VariableContext::default()));
    let outcome = rust_api_client_lib::script::run_phase_with_host(
        &[],
        &request,
        ScriptPhase::Before,
        variables,
        ScriptOptions::default(),
        std::sync::Arc::new(CompatibilityHost {
            headers: headers.clone(),
        }),
        rust_api_client_lib::cancel::CancellationToken::new(),
    )
    .expect("script runs");

    assert_eq!(
        outcome.variables.get_request_var("headerObject"),
        Some(&json!("abc"))
    );
    assert_eq!(
        outcome.variables.get_request_var("envName"),
        Some(&json!("03-staging"))
    );
    assert_eq!(
        outcome.variables.get_request_var("url"),
        Some(&json!("http://example.test/requests/1"))
    );
    assert_eq!(outcome.logs.len(), 1);
    assert_eq!(outcome.logs[0].level, ScriptLogLevel::Log);
    assert_eq!(outcome.logs[0].message, "seen x-jwt-token=abc");
    assert!(
        headers
            .lock()
            .unwrap()
            .iter()
            .any(|(name, value)| name == "x-added" && value == "1")
    );
}

#[test]
fn bru_delete_var_removes_only_the_request_temporary_value() {
    let mut variables = VariableContext::default();
    variables.set_request_var("token", json!("fake-request-token"));
    variables.set_env_file_var("token", json!("fake-environment-token"));

    let request = vec![script(ScriptStage::BeforeRequest, "bru.deleteVar('token')")];
    let outcome = run_phase(
        &[],
        &request,
        ScriptPhase::Before,
        variables,
        ScriptOptions::default(),
    )
    .expect("deleteVar is available");

    assert_eq!(outcome.variables.get_request_var("token"), None);
    assert_eq!(
        outcome.variables.get_env_var("token"),
        Some(&json!("fake-environment-token"))
    );
}

#[test]
fn header_list_upsert_overwrites_case_insensitively_and_later_scripts_read_it() {
    let headers = std::sync::Arc::new(std::sync::Mutex::new(vec![(
        "x-jwt-token".to_string(),
        "fake-old-token".to_string(),
    )]));
    let request = vec![
        script(
            ScriptStage::BeforeRequest,
            r#"
            req.headerList.upsert('X-JWT-Token', 'fake-new-token');
            req.headerList.upsert('Source-Type', 'web');
            bru.setVar('sameScriptByName', req.getHeader('x-jwt-token'));
            bru.setVar('sameScriptByObject', req.getHeaders()['x-jwt-token']);
            bru.setVar('sameScriptByInsertedHeader', req.getHeader('source-type'));
            req.headerList.each(header => {
                if (header.key.toLowerCase() === 'x-jwt-token') {
                    bru.setVar('sameScriptByList', header.value);
                }
            });
            "#,
        ),
        script(
            ScriptStage::BeforeRequest,
            r#"
            bru.setVar('readByName', req.getHeader('x-jwt-token'));
            req.headerList.each(header => {
                if (header.key.toLowerCase() === 'x-jwt-token') {
                    bru.setVar('readByList', header.value);
                }
            });
            "#,
        ),
    ];
    let outcome = rust_api_client_lib::script::run_phase_with_host(
        &[],
        &request,
        ScriptPhase::Before,
        std::sync::Arc::new(std::sync::Mutex::new(VariableContext::default())),
        ScriptOptions::default(),
        std::sync::Arc::new(CompatibilityHost {
            headers: headers.clone(),
        }),
        rust_api_client_lib::cancel::CancellationToken::new(),
    )
    .expect("headerList.upsert is available");

    assert_eq!(
        outcome.variables.get_request_var("sameScriptByName"),
        Some(&json!("fake-new-token"))
    );
    assert_eq!(
        outcome.variables.get_request_var("sameScriptByObject"),
        Some(&json!("fake-new-token"))
    );
    assert_eq!(
        outcome
            .variables
            .get_request_var("sameScriptByInsertedHeader"),
        Some(&json!("web"))
    );
    assert_eq!(
        outcome.variables.get_request_var("sameScriptByList"),
        Some(&json!("fake-new-token"))
    );
    assert_eq!(
        outcome.variables.get_request_var("readByName"),
        Some(&json!("fake-new-token"))
    );
    assert_eq!(
        outcome.variables.get_request_var("readByList"),
        Some(&json!("fake-new-token"))
    );
    assert_eq!(
        *headers.lock().unwrap(),
        vec![
            ("x-jwt-token".to_string(), "fake-new-token".to_string()),
            ("Source-Type".to_string(), "web".to_string()),
        ]
    );
}

#[test]
fn portal_script_syntax_runs_on_quickjs_with_a_fake_child_response() {
    let request = vec![script(
        ScriptStage::BeforeRequest,
        r#"
        const missing = ['required', 'missing-value'].filter(name => name.includes('missing'));
        const parts = [];
        for (const part of '/callback?code=fake-code'.split('&')) parts.push(part);
        let cleanup = 'pending';
        try {
            const code = String(parts[0]).match(/[?&]code=([^&#]+)/)?.[1];
            const expiresAt = Math.floor(Date.now() / 1000) + 60 * 60;
            const fakeToken = `fake.${code}.${expiresAt}`;
            const result = await bru.runRequest('_auth/portal-saml');
            const usable = !!fakeToken && result?.status === 302;
            bru.setVar('portalCompat', `${result.status}:${usable ? 'ok' : 'failed'}:${missing.length}`);
        } finally {
            cleanup = 'done';
        }
        bru.setVar('portalCleanup', cleanup);
        "#,
    )];
    let variables = std::sync::Arc::new(std::sync::Mutex::new(VariableContext::default()));
    let outcome = rust_api_client_lib::script::run_phase_with_host(
        &[],
        &request,
        ScriptPhase::Before,
        variables.clone(),
        ScriptOptions::default(),
        std::sync::Arc::new(CompatibilityHost {
            headers: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
        }),
        rust_api_client_lib::cancel::CancellationToken::new(),
    )
    .expect("Portal JavaScript syntax is supported");

    assert_eq!(
        outcome.variables.get_request_var("portalCompat"),
        Some(&json!("302:ok:1"))
    );
    assert_eq!(
        outcome.variables.get_request_var("portalCleanup"),
        Some(&json!("done"))
    );
}
