use super::model::*;
use jsonschema::Validator;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const SCHEMA_JSON: &str = include_str!("../../resources/opencollection-1.0.0.schema.json");
const ROOT_FILE_NAMES: [&str; 2] = ["opencollection.yml", "opencollection.yaml"];
const ENVIRONMENTS_DIR: &str = "environments";
const MAX_SCHEMA_DIAGNOSTICS: usize = 10;

struct SchemaSet {
    root: Validator,
    http_request: Validator,
    folder: Validator,
    environment: Validator,
}

fn schemas() -> &'static SchemaSet {
    static SCHEMAS: OnceLock<SchemaSet> = OnceLock::new();
    SCHEMAS.get_or_init(|| {
        let root_schema: Value =
            serde_json::from_str(SCHEMA_JSON).expect("embedded schema is JSON");
        SchemaSet {
            root: Validator::new(&root_schema).expect("embedded root schema compiles"),
            http_request: sub_schema_validator(&root_schema, "HttpRequest"),
            folder: sub_schema_validator(&root_schema, "Folder"),
            environment: sub_schema_validator(&root_schema, "Environment"),
        }
    })
}

fn sub_schema_validator(root_schema: &Value, definition: &str) -> Validator {
    let definition = root_schema
        .pointer(&format!("/$defs/{definition}"))
        .unwrap_or_else(|| panic!("schema definition {definition} is missing"))
        .as_object()
        .expect("schema definition is an object");

    let mut schema = Map::new();
    schema.insert(
        "$schema".to_string(),
        Value::String("http://json-schema.org/draft-07/schema#".to_string()),
    );
    schema.insert(
        "$defs".to_string(),
        root_schema
            .get("$defs")
            .cloned()
            .expect("root schema has $defs"),
    );
    for (key, value) in definition {
        schema.insert(key.clone(), value.clone());
    }
    Validator::new(&Value::Object(schema)).expect("embedded sub-schema compiles")
}

/// Discover the collection roots that should be opened for a directory.
///
/// When `directory` itself contains a root file it is a single collection and is
/// returned as-is. Otherwise its immediate subdirectories are scanned in name
/// order and every directory containing a root file is returned, which lets a
/// workspace directory group several sibling collections.
pub fn discover_collection_roots(directory: impl AsRef<Path>) -> Result<Vec<PathBuf>, LoadError> {
    let requested_root = directory.as_ref();
    if !requested_root.is_dir() {
        return Err(LoadError::MissingRoot {
            path: requested_root.to_path_buf(),
        });
    }
    let root = fs::canonicalize(requested_root).map_err(|source| LoadError::Io {
        path: requested_root.to_path_buf(),
        source,
    })?;

    if has_root_file(&root) {
        return Ok(vec![root]);
    }

    let entries = fs::read_dir(&root).map_err(|source| LoadError::Io {
        path: root.clone(),
        source,
    })?;
    let mut roots = Vec::new();
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if is_hidden(&path) || !entry.file_type().is_ok_and(|file_type| file_type.is_dir()) {
            continue;
        }
        if has_root_file(&path) {
            roots.push(fs::canonicalize(&path).unwrap_or(path));
        }
    }
    roots.sort();

    if roots.is_empty() {
        return Err(LoadError::NoCollections { path: root });
    }
    Ok(roots)
}

fn has_root_file(directory: &Path) -> bool {
    collection_root_file(directory).is_some()
}

pub fn collection_root_file(root: &Path) -> Option<PathBuf> {
    ROOT_FILE_NAMES
        .iter()
        .map(|name| root.join(name))
        .find(|path| path.is_file())
}

/// Load a directory-style OpenCollection.
///
/// `root` must contain `opencollection.yml` (or `.yaml`). Per-file problems are
/// returned as diagnostics on the collection; only a missing or unreadable root
/// file, or an ambiguous environment name, aborts the load.
pub fn load_collection(root: impl AsRef<Path>) -> Result<Collection, LoadError> {
    let requested_root = root.as_ref();
    if !requested_root.is_dir() {
        return Err(LoadError::MissingRoot {
            path: requested_root.to_path_buf(),
        });
    }
    let root = fs::canonicalize(requested_root).map_err(|source| LoadError::Io {
        path: requested_root.to_path_buf(),
        source,
    })?;

    let root_file =
        collection_root_file(&root).ok_or_else(|| LoadError::MissingRoot { path: root.clone() })?;

    let root_text = fs::read_to_string(&root_file).map_err(|source| LoadError::Io {
        path: root_file.clone(),
        source,
    })?;
    let root_value: Value =
        serde_yaml_ng::from_str(&root_text).map_err(|error| LoadError::InvalidRoot {
            path: root_file.clone(),
            message: yaml_error_message(&error),
        })?;
    if !root_value.is_object() {
        return Err(LoadError::InvalidRoot {
            path: root_file.clone(),
            message: "collection root must be a YAML mapping".to_string(),
        });
    }

    let mut loader = Loader {
        root: root.clone(),
        collection: Collection::new(root),
        seen_request_paths: BTreeMap::new(),
    };
    loader.load_root(&root_file, &root_value)?;
    Ok(loader.collection)
}

struct Loader {
    root: PathBuf,
    collection: Collection,
    seen_request_paths: BTreeMap<String, PathBuf>,
}

impl Loader {
    fn load_root(&mut self, root_file: &Path, root_value: &Value) -> Result<(), LoadError> {
        for diagnostic in validate(&schemas().root, root_value, root_file) {
            self.collection.push_diagnostic(diagnostic);
        }

        self.collection.info = CollectionInfo {
            name: string_at(root_value, "/info/name"),
            version: string_at(root_value, "/info/version"),
        };

        let collection_defaults = parse_request_defaults(root_value.get("request"));
        self.collection.defaults = collection_defaults;
        self.collection.proxy = root_value.pointer("/config/proxy").cloned();
        self.collection.client_certificates = root_value
            .pointer("/config/clientCertificates")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();

        if root_value
            .get("items")
            .and_then(Value::as_array)
            .is_some_and(|items| !items.is_empty())
        {
            self.collection.push_diagnostic(Diagnostic {
                path: root_file.to_path_buf(),
                field: Some("/items".to_string()),
                kind: DiagnosticKind::UnsupportedFeature,
                message: "inline collection items are not supported; use directory request files"
                    .to_string(),
                blocks_execution: true,
            });
        }

        let environments = self.load_environments(root_file, root_value)?;
        self.collection.environments = environments;

        let mut items = Vec::new();
        self.scan_directory(self.root.clone(), String::new(), &mut items);
        self.collection.items = items;

        Ok(())
    }

    fn load_environments(
        &mut self,
        root_file: &Path,
        root_value: &Value,
    ) -> Result<Vec<Environment>, LoadError> {
        let mut environments: Vec<Environment> = Vec::new();
        let mut sources: HashMap<String, Vec<PathBuf>> = HashMap::new();

        if let Some(inline) = root_value
            .pointer("/config/environments")
            .and_then(Value::as_array)
        {
            for environment in inline {
                for diagnostic in validate(&schemas().environment, environment, root_file) {
                    self.collection.push_diagnostic(diagnostic);
                }
                if let Some(environment) = parse_environment(environment, root_file, "") {
                    sources
                        .entry(environment.name.clone())
                        .or_default()
                        .push(root_file.to_path_buf());
                    environments.push(environment);
                }
            }
        }

        let directory = self.root.join(ENVIRONMENTS_DIR);
        if directory.is_dir() {
            for path in sorted_files(&directory) {
                if !is_yaml_file(&path) || is_hidden(&path) {
                    continue;
                }
                let text = match fs::read_to_string(&path) {
                    Ok(text) => text,
                    Err(error) => {
                        self.collection.push_diagnostic(Diagnostic {
                            path: path.clone(),
                            field: None,
                            kind: DiagnosticKind::Io,
                            message: format!("failed to read environment file: {error}"),
                            blocks_execution: true,
                        });
                        continue;
                    }
                };
                let value: Value = match serde_yaml_ng::from_str(&text) {
                    Ok(value) => value,
                    Err(error) => {
                        self.collection.push_diagnostic(Diagnostic {
                            path: path.clone(),
                            field: None,
                            kind: DiagnosticKind::InvalidYaml,
                            message: yaml_error_message(&error),
                            blocks_execution: true,
                        });
                        continue;
                    }
                };
                for diagnostic in validate(&schemas().environment, &value, &path) {
                    self.collection.push_diagnostic(diagnostic);
                }
                self.report_unsupported_environment_fields(&value, &path);
                if let Some(environment) = parse_environment(&value, &path, &text) {
                    sources
                        .entry(environment.name.clone())
                        .or_default()
                        .push(path.clone());
                    environments.push(environment);
                }
            }
        }

        if let Some((name, paths)) = sources.iter().find(|(_, paths)| paths.len() > 1) {
            return Err(LoadError::DuplicateEnvironment {
                name: name.clone(),
                paths: paths.clone(),
            });
        }

        Ok(environments)
    }

    fn report_unsupported_environment_fields(&mut self, value: &Value, path: &Path) {
        for (field, message) in [
            (
                "/externalSecrets",
                "external secret sources are not supported in the first version",
            ),
            (
                "/dotEnvFilePath",
                ".env file loading is not supported in the first version",
            ),
            (
                "/clientCertificates",
                "client certificates are not supported in the first version",
            ),
            (
                "/extends",
                "environment inheritance is not supported in the first version",
            ),
        ] {
            if value.pointer(field).is_some() {
                self.collection.push_diagnostic(Diagnostic {
                    path: path.to_path_buf(),
                    field: Some(field.to_string()),
                    kind: DiagnosticKind::UnsupportedFeature,
                    message: message.to_string(),
                    blocks_execution: false,
                });
            }
        }
    }

    fn scan_directory(&mut self, directory: PathBuf, relative: String, items: &mut Vec<Item>) {
        let mut entries: Vec<_> = match fs::read_dir(&directory) {
            Ok(entries) => entries.filter_map(Result::ok).collect(),
            Err(error) => {
                self.collection.push_diagnostic(Diagnostic {
                    path: directory,
                    field: None,
                    kind: DiagnosticKind::Io,
                    message: format!("failed to read directory: {error}"),
                    blocks_execution: true,
                });
                return;
            }
        };
        entries.sort_by_key(|entry| entry.file_name());

        for entry in entries {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            if relative.is_empty() && name == ENVIRONMENTS_DIR {
                continue;
            }

            let child_relative = if relative.is_empty() {
                name.clone()
            } else {
                format!("{relative}/{name}")
            };

            match entry.file_type() {
                Ok(file_type) if file_type.is_dir() => {
                    self.warn_incompatible_name(&path, &name);
                    let folder =
                        self.load_folder(&path, &child_relative, &[], &RequestDefaults::default());
                    items.push(Item::Folder(Box::new(folder)));
                }
                Ok(file_type) if file_type.is_file() && is_yaml_file(&path) => {
                    if is_reserved_file(&name) {
                        continue;
                    }
                    self.warn_incompatible_name(&path, &name);
                    let id = strip_yaml_extension(&child_relative);
                    items.push(self.load_request(&path, id, &[], &RequestDefaults::default()));
                }
                _ => {}
            }
        }
    }

    fn warn_incompatible_name(&mut self, path: &Path, name: &str) {
        if super::mutate::validate_name(name).is_err() {
            self.collection.push_diagnostic(Diagnostic {
                path: path.to_path_buf(),
                field: None,
                kind: DiagnosticKind::UnsupportedFeature,
                message: "File or folder name is incompatible with Windows; rename it before copying this collection to Windows".to_string(),
                blocks_execution: false,
            });
        }
    }

    fn load_folder(
        &mut self,
        directory: &Path,
        relative: &str,
        inherited_blocks: &[Diagnostic],
        inherited_defaults: &RequestDefaults,
    ) -> Folder {
        let folder_file = ["folder.yml", "folder.yaml"]
            .iter()
            .map(|name| directory.join(name))
            .find(|path| path.is_file());
        let mut name = directory
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| relative.to_string());
        let mut defaults = RequestDefaults::default();
        let mut folder_blocks = inherited_blocks.to_vec();

        if let Some(folder_file) = folder_file {
            match fs::read_to_string(&folder_file)
                .map_err(|error| (DiagnosticKind::Io, error.to_string()))
                .and_then(|text| {
                    serde_yaml_ng::from_str::<Value>(&text)
                        .map_err(|error| (DiagnosticKind::InvalidYaml, yaml_error_message(&error)))
                }) {
                Ok(value) => {
                    let schema_diagnostics = validate(&schemas().folder, &value, &folder_file);
                    for diagnostic in schema_diagnostics {
                        self.collection.push_diagnostic(diagnostic.clone());
                        if diagnostic.blocks_execution {
                            folder_blocks.push(diagnostic);
                        }
                    }

                    if let Some(folder_name) = string_at(&value, "/info/name") {
                        name = folder_name;
                    }
                    defaults = parse_request_defaults(value.get("request"));

                    if defaults.auth.as_ref().is_some_and(
                        |auth| !matches!(auth, Value::String(value) if value == "inherit"),
                    ) {
                        self.push_blocking_folder_diagnostic(
                            &folder_file,
                            "/request/auth",
                            "folder-level authentication is not supported; requests in this folder are blocked",
                            &mut folder_blocks,
                        );
                    }
                    if defaults
                        .scripts
                        .iter()
                        .any(|s| matches!(s.stage, ScriptStage::Unsupported(_)))
                    {
                        self.push_blocking_folder_diagnostic(
                            &folder_file,
                            "/request/scripts",
                            "unsupported folder script stage; requests in this folder are blocked",
                            &mut folder_blocks,
                        );
                    }
                    if value
                        .pointer("/request/metadata")
                        .and_then(Value::as_array)
                        .is_some_and(|metadata| !metadata.is_empty())
                    {
                        self.push_blocking_folder_diagnostic(
                            &folder_file,
                            "/request/metadata",
                            "gRPC metadata defaults are not supported in the first version",
                            &mut folder_blocks,
                        );
                    }
                    if value
                        .get("items")
                        .and_then(Value::as_array)
                        .is_some_and(|items| !items.is_empty())
                    {
                        self.push_blocking_folder_diagnostic(
                            &folder_file,
                            "/items",
                            "inline folder items are not supported; use directory request files",
                            &mut folder_blocks,
                        );
                    }
                    if defaults.settings.is_some() {
                        self.push_blocking_folder_diagnostic(
                            &folder_file,
                            "/request/settings",
                            "folder-level request settings are not supported; requests in this folder are blocked",
                            &mut folder_blocks,
                        );
                    }
                }
                Err((kind, message)) => {
                    let diagnostic = Diagnostic {
                        path: folder_file.clone(),
                        field: None,
                        kind,
                        message,
                        blocks_execution: true,
                    };
                    self.collection.push_diagnostic(diagnostic.clone());
                    folder_blocks.push(diagnostic);
                }
            }
        }

        let mut effective_defaults = inherited_defaults.clone();
        effective_defaults.headers.extend(defaults.headers.clone());
        effective_defaults
            .variables
            .extend(defaults.variables.clone());

        let mut items = Vec::new();
        self.scan_folder_items(
            directory,
            relative,
            &folder_blocks,
            &effective_defaults,
            &mut items,
        );

        Folder {
            name,
            path: directory.to_path_buf(),
            relative_path: relative.to_string(),
            defaults,
            items,
        }
    }

    fn push_blocking_folder_diagnostic(
        &mut self,
        path: &Path,
        field: &str,
        message: &str,
        blocks: &mut Vec<Diagnostic>,
    ) {
        let diagnostic = Diagnostic {
            path: path.to_path_buf(),
            field: Some(field.to_string()),
            kind: DiagnosticKind::UnsupportedFeature,
            message: message.to_string(),
            blocks_execution: true,
        };
        self.collection.push_diagnostic(diagnostic.clone());
        blocks.push(diagnostic);
    }

    fn scan_folder_items(
        &mut self,
        directory: &Path,
        relative: &str,
        folder_blocks: &[Diagnostic],
        defaults: &RequestDefaults,
        items: &mut Vec<Item>,
    ) {
        let mut entries: Vec<_> = match fs::read_dir(directory) {
            Ok(entries) => entries.filter_map(Result::ok).collect(),
            Err(error) => {
                self.collection.push_diagnostic(Diagnostic {
                    path: directory.to_path_buf(),
                    field: None,
                    kind: DiagnosticKind::Io,
                    message: format!("failed to read folder: {error}"),
                    blocks_execution: true,
                });
                return;
            }
        };
        entries.sort_by_key(|entry| entry.file_name());

        for entry in entries {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let child_relative = if relative.is_empty() {
                name.clone()
            } else {
                format!("{relative}/{name}")
            };

            match entry.file_type() {
                Ok(file_type) if file_type.is_dir() => {
                    self.warn_incompatible_name(&path, &name);
                    let folder = self.load_folder(&path, &child_relative, folder_blocks, defaults);
                    items.push(Item::Folder(Box::new(folder)));
                }
                Ok(file_type) if file_type.is_file() && is_yaml_file(&path) => {
                    if is_reserved_file(&name) {
                        continue;
                    }
                    self.warn_incompatible_name(&path, &name);
                    let id = strip_yaml_extension(&child_relative);
                    items.push(self.load_request(&path, id, folder_blocks, defaults));
                }
                _ => {}
            }
        }
    }

    fn load_request(
        &mut self,
        path: &Path,
        id: String,
        inherited_blocks: &[Diagnostic],
        inherited_defaults: &RequestDefaults,
    ) -> Item {
        let fallback_name = path
            .file_stem()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| id.clone());

        if let Some(existing_path) = self.seen_request_paths.get(&id).cloned() {
            let diagnostic = Diagnostic {
                path: path.to_path_buf(),
                field: None,
                kind: DiagnosticKind::DuplicatePath,
                message: format!(
                    "request path `{id}` is already defined by {}",
                    existing_path.display()
                ),
                blocks_execution: true,
            };
            self.collection.push_diagnostic(diagnostic.clone());
            if let Some(existing) = self.collection.requests.get_mut(&id) {
                existing.status = RequestStatus::Blocked;
                existing.diagnostics.push(diagnostic);
            }
            return Item::Unsupported(UnsupportedItem {
                name: fallback_name,
                path: path.to_path_buf(),
                reason: format!("duplicate request path `{id}`"),
            });
        }
        self.seen_request_paths
            .insert(id.clone(), path.to_path_buf());

        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) => {
                let diagnostic = Diagnostic {
                    path: path.to_path_buf(),
                    field: None,
                    kind: DiagnosticKind::Io,
                    message: format!("failed to read request file: {error}"),
                    blocks_execution: true,
                };
                self.collection.push_diagnostic(diagnostic);
                return Item::Unsupported(UnsupportedItem {
                    name: fallback_name,
                    path: path.to_path_buf(),
                    reason: "request file could not be read".to_string(),
                });
            }
        };
        let value: Value = match serde_yaml_ng::from_str(&text) {
            Ok(value) => value,
            Err(error) => {
                let diagnostic = Diagnostic {
                    path: path.to_path_buf(),
                    field: None,
                    kind: DiagnosticKind::InvalidYaml,
                    message: yaml_error_message(&error),
                    blocks_execution: true,
                };
                self.collection.push_diagnostic(diagnostic);
                return Item::Unsupported(UnsupportedItem {
                    name: fallback_name,
                    path: path.to_path_buf(),
                    reason: "request file is not valid YAML".to_string(),
                });
            }
        };

        if value.get("http").is_none()
            && let Some(reason) = unsupported_item_reason(&value)
        {
            let diagnostic = Diagnostic {
                path: path.to_path_buf(),
                field: None,
                kind: DiagnosticKind::UnsupportedFeature,
                message: reason.clone(),
                blocks_execution: true,
            };
            self.collection.push_diagnostic(diagnostic);
            return Item::Unsupported(UnsupportedItem {
                name: fallback_name,
                path: path.to_path_buf(),
                reason,
            });
        }

        let schema_value = schema_validation_value(&value);
        let schema_diagnostics = validate(&schemas().http_request, &schema_value, path);
        let mut diagnostics = Vec::new();
        for diagnostic in schema_diagnostics {
            diagnostics.push(diagnostic);
        }

        let name = string_at(&value, "/info/name").unwrap_or(fallback_name);
        let method = string_at(&value, "/http/method");
        let url = string_at(&value, "/http/url");

        if method.is_none() {
            diagnostics.push(self.request_diagnostic(
                path,
                "/http/method",
                DiagnosticKind::MissingExecutionField,
                "HTTP request is missing a method",
            ));
        }
        if url.is_none() {
            diagnostics.push(self.request_diagnostic(
                path,
                "/http/url",
                DiagnosticKind::MissingExecutionField,
                "HTTP request is missing a URL",
            ));
        }

        let scripts = parse_scripts(value.pointer("/runtime/scripts"));
        if scripts
            .iter()
            .any(|script| matches!(script.stage, ScriptStage::Unsupported(_)))
        {
            diagnostics.push(self.request_diagnostic(
                path,
                "/runtime/scripts",
                DiagnosticKind::UnsupportedFeature,
                "tests, hooks and gRPC scripts are not supported in the first version",
            ));
        }

        if value
            .pointer("/runtime/actions")
            .and_then(Value::as_array)
            .is_some_and(|actions| !actions.is_empty())
        {
            diagnostics.push(self.request_diagnostic(
                path,
                "/runtime/actions",
                DiagnosticKind::UnsupportedFeature,
                "runtime actions are not supported in the first version",
            ));
        }
        if value.pointer("/app").is_some() {
            diagnostics.push(self.request_diagnostic(
                path,
                "/app",
                DiagnosticKind::UnsupportedFeature,
                "request apps are not supported in the first version",
            ));
        }

        let auth = value.pointer("/http/auth").cloned();
        if let Some(auth) = &auth
            && !is_supported_auth(auth)
        {
            diagnostics.push(self.request_diagnostic(
                path,
                "/http/auth",
                DiagnosticKind::UnsupportedFeature,
                "supported authentication types are Basic, Bearer, API Key and OAuth2 token references; Digest and NTLM are not supported",
            ));
        }

        let body = value.pointer("/http/body").cloned();
        if let Some(body) = &body
            && body_is_unsupported(body)
        {
            diagnostics.push(self.request_diagnostic(
                path,
                "/http/body",
                DiagnosticKind::UnsupportedFeature,
                "this request body type is not supported in the first version",
            ));
        }

        let params = parse_params(value.pointer("/http/params"));
        if params
            .iter()
            .any(|param| param.kind.as_deref().is_some_and(|kind| kind != "query"))
        {
            diagnostics.push(self.request_diagnostic(
                path,
                "/http/params",
                DiagnosticKind::UnsupportedFeature,
                "path parameters are not supported in the first version",
            ));
        }

        let mut all_diagnostics = diagnostics.clone();
        all_diagnostics.extend(inherited_blocks.iter().cloned());
        let status = if all_diagnostics
            .iter()
            .any(|diagnostic| diagnostic.blocks_execution)
        {
            RequestStatus::Blocked
        } else {
            RequestStatus::Executable
        };
        for diagnostic in &diagnostics {
            self.collection.push_diagnostic(diagnostic.clone());
        }

        let own_headers = parse_headers(value.pointer("/http/headers"));
        let mut inherited_headers = inherited_defaults.headers.clone();
        inherited_headers.extend(own_headers.clone());
        let own_variables = parse_variables(value.pointer("/runtime/variables"));
        let mut inherited_variables = inherited_defaults.variables.clone();
        inherited_variables.extend(own_variables.clone());

        let request = Request {
            id: id.clone(),
            name: name.clone(),
            path: path.to_path_buf(),
            method,
            url,
            headers: inherited_headers,
            own_headers,
            params,
            body,
            auth,
            settings: value.get("settings").cloned(),
            variables: inherited_variables,
            own_variables,
            scripts,
            status,
            diagnostics: all_diagnostics,
            raw: value,
            source_hash: super::save::hash_bytes(text.as_bytes()),
            source: text,
        };
        self.collection.requests.insert(id.clone(), request);

        Item::Request(RequestRef {
            id,
            name,
            path: path.to_path_buf(),
        })
    }

    fn request_diagnostic(
        &mut self,
        path: &Path,
        field: &str,
        kind: DiagnosticKind,
        message: &str,
    ) -> Diagnostic {
        Diagnostic {
            path: path.to_path_buf(),
            field: Some(field.to_string()),
            kind,
            message: message.to_string(),
            blocks_execution: true,
        }
    }
}

fn validate(validator: &Validator, value: &Value, path: &Path) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for error in validator.iter_errors(value) {
        let field = error.instance_path().to_string();
        let field = if field.is_empty() { None } else { Some(field) };
        let message = error.to_string();
        if !seen.insert((field.clone(), message.clone())) {
            continue;
        }
        diagnostics.push(Diagnostic {
            path: path.to_path_buf(),
            field,
            kind: DiagnosticKind::SchemaViolation,
            message,
            blocks_execution: true,
        });
        if diagnostics.len() >= MAX_SCHEMA_DIAGNOSTICS {
            break;
        }
    }
    diagnostics
}

fn parse_environment(value: &Value, path: &Path, source: &str) -> Option<Environment> {
    let name = string_at(value, "/name")?;
    Some(Environment {
        name,
        path: path.to_path_buf(),
        variables: parse_variables(value.get("variables")),
        source: source.to_string(),
        source_hash: super::save::hash_bytes(source.as_bytes()),
    })
}

pub fn parse_request_defaults(value: Option<&Value>) -> RequestDefaults {
    let Some(value) = value else {
        return RequestDefaults::default();
    };
    RequestDefaults {
        headers: parse_headers(value.get("headers")),
        variables: parse_variables(value.get("variables")),
        scripts: parse_scripts(value.get("scripts")),
        auth: value.get("auth").cloned(),
        settings: value.get("settings").cloned(),
    }
}

fn parse_headers(value: Option<&Value>) -> Vec<Header> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|header| {
            Some(Header {
                name: header.get("name")?.as_str()?.to_string(),
                value: header.get("value")?.as_str()?.to_string(),
                disabled: header
                    .get("disabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            })
        })
        .collect()
}

fn parse_params(value: Option<&Value>) -> Vec<Param> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|param| {
            Some(Param {
                name: param.get("name")?.as_str()?.to_string(),
                value: param.get("value")?.as_str()?.to_string(),
                kind: param.get("type")?.as_str().map(str::to_string),
                disabled: param
                    .get("disabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            })
        })
        .collect()
}

fn parse_variables(value: Option<&Value>) -> Vec<Variable> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|variable| {
            Some(Variable {
                name: variable.get("name")?.as_str()?.to_string(),
                value: variable.get("value").map(normalize_variable_value),
                value_type: variable
                    .get("type")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                disabled: variable
                    .get("disabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                secret: variable
                    .get("secret")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            })
        })
        .collect()
}

fn normalize_variable_value(value: &Value) -> Value {
    if let Some(values) = value.as_array() {
        let selected = values
            .iter()
            .find(|variant| {
                variant
                    .get("selected")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
            })
            .or_else(|| values.first());
        return selected
            .and_then(|variant| variant.get("value"))
            .map(normalize_variable_value)
            .unwrap_or_else(|| value.clone());
    }
    let Some(object) = value.as_object() else {
        return value.clone();
    };
    let Some(kind) = object.get("type").and_then(Value::as_str) else {
        return value.clone();
    };
    let data = object.get("data").and_then(Value::as_str);
    match kind {
        "string" => data.map_or(Value::Null, |value| Value::String(value.to_string())),
        "number" => data
            .and_then(|value| serde_json::from_str::<Value>(value).ok())
            .filter(Value::is_number)
            .unwrap_or(Value::Null),
        "boolean" => match data.map(str::trim) {
            Some("true") => Value::Bool(true),
            Some("false") => Value::Bool(false),
            _ => Value::Null,
        },
        "null" => Value::Null,
        "object" => data
            .and_then(|value| serde_json::from_str::<Value>(value).ok())
            .unwrap_or(Value::Null),
        _ => value.clone(),
    }
}

fn parse_scripts(value: Option<&Value>) -> Vec<Script> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|script| {
            let stage = match script.get("type")?.as_str()? {
                "before-request" => ScriptStage::BeforeRequest,
                "after-response" => ScriptStage::AfterResponse,
                other => ScriptStage::Unsupported(other.to_string()),
            };
            Some(Script {
                stage,
                code: script
                    .get("code")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
            })
        })
        .collect()
}

fn unsupported_item_reason(value: &Value) -> Option<String> {
    if value.get("graphql").is_some() {
        return Some("GraphQL requests are not supported in the first version".to_string());
    }
    if value.get("grpc").is_some() {
        return Some("gRPC requests are not supported in the first version".to_string());
    }
    if value.get("websocket").is_some() {
        return Some("WebSocket requests are not supported in the first version".to_string());
    }
    if value.get("script").is_some() {
        return Some("standalone script files are not supported in the first version".to_string());
    }
    if value.get("code").is_some() && value.get("info").is_some() {
        return Some("collection apps are not supported in the first version".to_string());
    }
    Some("file is not an executable HTTP request".to_string())
}

fn body_is_unsupported(body: &Value) -> bool {
    if body.is_array() {
        return true;
    }
    match body.get("type").and_then(Value::as_str) {
        Some("json" | "text" | "form-urlencoded" | "multipart-form" | "file") => false,
        Some("xml" | "sparql" | "graphql") => true,
        _ => true,
    }
}

fn schema_validation_value(value: &Value) -> Value {
    let is_empty_multipart = value
        .pointer("/http/body/type")
        .and_then(Value::as_str)
        .is_some_and(|kind| kind == "multipart-form")
        && value.pointer("/http/body/data").is_none();
    if !is_empty_multipart {
        return value.clone();
    }

    let mut normalized = value.clone();
    if let Some(body) = normalized
        .pointer_mut("/http/body")
        .and_then(Value::as_object_mut)
    {
        body.insert("data".to_string(), Value::Array(Vec::new()));
    }
    normalized
}

fn is_supported_auth(auth: &Value) -> bool {
    match auth {
        Value::String(value) => value == "inherit",
        Value::Object(object) => matches!(
            object.get("type").and_then(Value::as_str),
            Some("basic" | "bearer" | "apikey" | "oauth2")
        ),
        _ => false,
    }
}

fn string_at(value: &Value, pointer: &str) -> Option<String> {
    value.pointer(pointer)?.as_str().map(str::to_string)
}

fn yaml_error_message(error: &serde_yaml_ng::Error) -> String {
    match error.location() {
        Some(location) => format!(
            "line {}, column {}: {error}",
            location.line(),
            location.column()
        ),
        None => error.to_string(),
    }
}

fn is_yaml_file(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("yml") || extension.eq_ignore_ascii_case("yaml")
        })
}

fn is_reserved_file(name: &str) -> bool {
    name == "folder.yml"
        || name == "folder.yaml"
        || name == "workspace.yml"
        || name == "workspace.yaml"
        || ROOT_FILE_NAMES.contains(&name)
}

fn is_hidden(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with('.'))
}

fn strip_yaml_extension(relative: &str) -> String {
    relative
        .strip_suffix(".yaml")
        .or_else(|| relative.strip_suffix(".yml"))
        .unwrap_or(relative)
        .to_string()
}

fn sorted_files(directory: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut files: Vec<_> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|file_type| file_type.is_file()))
        .map(|entry| entry.path())
        .collect();
    files.sort();
    files
}
