use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

use crate::collection::{Collection, Environment, Request, Variable};

mod dotenv;

pub const MAX_EXPANSION_DEPTH: usize = 8;

/// The layer that defines a variable, as shown to the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VariableSource {
    Environment,
    Request,
    Collection,
}

impl VariableSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Environment => "environment",
            Self::Request => "request",
            Self::Collection => "collection",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct VariableEntry<'a> {
    pub name: &'a str,
    pub value: &'a Value,
    pub source: VariableSource,
}

/// Variable layers in resolution order. The first layer that defines a name wins.
#[derive(Debug, Clone, Default)]
pub struct VariableContext {
    pub request_temp: BTreeMap<String, Value>,
    pub environment_session: BTreeMap<String, Value>,
    pub environment_private: BTreeMap<String, Value>,
    pub environment_file: BTreeMap<String, Value>,
    pub request_file: BTreeMap<String, Value>,
    pub collection_defaults: BTreeMap<String, Value>,
    dotenv_values: BTreeMap<String, Value>,
    dotenv_references: BTreeSet<String>,
}

impl VariableContext {
    pub fn from_collection(
        collection: &Collection,
        environment: Option<&Environment>,
        request: &Request,
    ) -> Self {
        let mut context = Self::default();
        let collection_environment = environment.and_then(|selected| {
            collection
                .environments
                .iter()
                .find(|candidate| candidate.name == selected.name)
        });
        let collection_environment_references = collection_environment
            .map(dotenv::environment_references)
            .unwrap_or_default();
        let workspace_variables_with_references = environment
            .map(|selected| dotenv::variables_with_references(&selected.variables))
            .unwrap_or_default();
        let mut dotenv_references = dotenv::request_references(collection, environment, request);
        dotenv_references.extend(collection_environment_references.iter().cloned());

        fill_layer(
            &mut context.collection_defaults,
            &collection.defaults.variables,
        );
        fill_layer(&mut context.request_file, &request.variables);
        if let Some(environment) = environment {
            fill_layer(&mut context.environment_file, &environment.variables);
        }

        let mut collection_fallback_names = BTreeSet::new();
        if !collection_environment_references.is_empty()
            && let (Some(workspace_environment), Some(collection_environment)) =
                (environment, collection_environment)
        {
            let workspace_names: BTreeSet<_> = workspace_environment
                .variables
                .iter()
                .map(|variable| variable.name.as_str())
                .collect();

            for variable in &collection_environment.variables {
                if variable.disabled
                    || variable.secret
                    || !variable.name.starts_with("omp-saml-")
                    || workspace_names.contains(variable.name.as_str())
                    || variable.value.is_none()
                {
                    continue;
                }

                let references = variable
                    .value
                    .as_ref()
                    .map(dotenv::value_references)
                    .unwrap_or_default();
                if is_credential_name(&variable.name) && references.is_empty() {
                    continue;
                }

                if let Some(value) = &variable.value {
                    context
                        .environment_file
                        .insert(variable.name.clone(), value.clone());
                    if !references.is_empty() {
                        collection_fallback_names.insert(variable.name.clone());
                    }
                }
            }
        }

        context.dotenv_values = dotenv::load_referenced(&collection.root, &dotenv_references);
        context.dotenv_references = dotenv_references;

        for name in workspace_variables_with_references {
            if let Ok(value) = context.resolve_value(&name) {
                context.environment_file.insert(name, value);
            }
        }

        for name in collection_fallback_names {
            if let Ok(value) = context.resolve_value(&name) {
                context.environment_file.insert(name, value);
            } else {
                context.environment_file.remove(&name);
            }
        }
        context
    }

    pub fn set_request_var(&mut self, name: impl Into<String>, value: Value) {
        self.request_temp.insert(name.into(), value);
    }

    pub fn set_env_var(&mut self, name: impl Into<String>, value: Value) {
        self.environment_session.insert(name.into(), value);
    }

    pub fn set_env_private_var(&mut self, name: impl Into<String>, value: Value) {
        self.environment_private.insert(name.into(), value);
    }

    pub fn set_env_file_var(&mut self, name: impl Into<String>, value: Value) {
        self.environment_file.insert(name.into(), value);
    }

    pub fn set_request_file_var(&mut self, name: impl Into<String>, value: Value) {
        self.request_file.insert(name.into(), value);
    }

    pub fn set_collection_default_var(&mut self, name: impl Into<String>, value: Value) {
        self.collection_defaults.insert(name.into(), value);
    }

    pub fn get_request_var(&self, name: &str) -> Option<&Value> {
        self.request_temp.get(name)
    }

    pub fn get_env_var(&self, name: &str) -> Option<&Value> {
        self.environment_session
            .get(name)
            .or_else(|| self.environment_private.get(name))
            .or_else(|| self.environment_file.get(name))
            .or_else(|| self.dotenv_value(name))
    }

    /// Return the non-empty values read from the collection `.env` file for
    /// explicit `process.env.NAME` references in this request context.
    pub fn dotenv_redactions(&self) -> Vec<String> {
        self.dotenv_references
            .iter()
            .filter_map(|name| self.dotenv_values.get(name))
            .filter_map(Value::as_str)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    /// Resolve a placeholder to a JSON value, expanding placeholders inside string values.
    pub fn resolve_value(&self, name: &str) -> Result<Value, VariableError> {
        self.resolve_name(name, &mut Vec::new(), MAX_EXPANSION_DEPTH)
    }

    /// Resolve all `{{name}}` placeholders in a string.
    pub fn interpolate(&self, text: &str) -> Result<String, VariableError> {
        self.expand_string(text, &mut Vec::new(), MAX_EXPANSION_DEPTH)
    }

    /// List the effective variable definitions in the same precedence order
    /// used by [`Self::resolve_value`]. Each name appears once.
    pub fn entries(&self) -> Vec<VariableEntry<'_>> {
        let mut seen = BTreeSet::new();
        let mut entries = Vec::new();
        for (source, layer) in [
            (VariableSource::Environment, &self.environment_session),
            (VariableSource::Environment, &self.environment_private),
            (VariableSource::Environment, &self.environment_file),
            (VariableSource::Request, &self.request_file),
            (VariableSource::Collection, &self.collection_defaults),
        ] {
            for (name, value) in layer {
                if seen.insert(name.as_str()) {
                    entries.push(VariableEntry {
                        name,
                        value,
                        source,
                    });
                }
            }
        }
        entries.sort_by(|left, right| left.name.cmp(right.name));
        entries
    }

    fn resolve_name(
        &self,
        name: &str,
        stack: &mut Vec<String>,
        remaining: usize,
    ) -> Result<Value, VariableError> {
        if let Some(position) = stack.iter().position(|entry| entry == name) {
            let mut chain = stack[position..].to_vec();
            chain.push(name.to_string());
            return Err(VariableError::Cycle {
                chain: chain.join(" -> "),
            });
        }
        if remaining == 0 {
            return Err(VariableError::DepthExceeded {
                max: MAX_EXPANSION_DEPTH,
            });
        }

        let value = self
            .get_raw(name)
            .ok_or_else(|| VariableError::Missing {
                name: name.to_string(),
            })?
            .clone();

        match value {
            Value::String(text) => {
                stack.push(name.to_string());
                let expanded = self.expand_string(&text, stack, remaining - 1);
                stack.pop();
                Ok(Value::String(expanded?))
            }
            other => Ok(other),
        }
    }

    fn expand_string(
        &self,
        text: &str,
        stack: &mut Vec<String>,
        remaining: usize,
    ) -> Result<String, VariableError> {
        let mut output = String::with_capacity(text.len());
        let mut rest = text;

        while let Some(start) = rest.find("{{") {
            output.push_str(&rest[..start]);
            let after_open = &rest[start + 2..];
            let Some(end) = after_open.find("}}") else {
                output.push_str("{{");
                rest = after_open;
                continue;
            };
            let name = after_open[..end].trim();
            if name.is_empty() {
                return Err(VariableError::Missing {
                    name: String::new(),
                });
            }
            let value = self.resolve_name(name, stack, remaining)?;
            output.push_str(&scalar_to_string(&value, name)?);
            rest = &after_open[end + 2..];
        }

        output.push_str(rest);
        Ok(output)
    }

    fn get_raw(&self, name: &str) -> Option<&Value> {
        self.request_temp
            .get(name)
            .or_else(|| self.environment_session.get(name))
            .or_else(|| self.environment_private.get(name))
            .or_else(|| self.environment_file.get(name))
            .or_else(|| self.request_file.get(name))
            .or_else(|| self.collection_defaults.get(name))
            .or_else(|| self.dotenv_value(name))
    }

    fn dotenv_value(&self, name: &str) -> Option<&Value> {
        let name = name.strip_prefix("process.env.").unwrap_or(name);
        self.dotenv_references
            .contains(name)
            .then(|| self.dotenv_values.get(name))
            .flatten()
    }
}

fn is_credential_name(name: &str) -> bool {
    let normalized = name.to_ascii_lowercase();
    [
        "token",
        "authorization",
        "password",
        "secret",
        "credential",
        "cookie",
        "api-key",
        "api_key",
        "apikey",
    ]
    .iter()
    .any(|marker| normalized.contains(marker))
}

fn fill_layer(layer: &mut BTreeMap<String, Value>, variables: &[Variable]) {
    for variable in variables {
        if variable.disabled {
            continue;
        }
        if let Some(value) = &variable.value {
            layer.insert(variable.name.clone(), value.clone());
        }
    }
}

pub(crate) fn scalar_to_string(value: &Value, name: &str) -> Result<String, VariableError> {
    match value {
        Value::String(value) => Ok(value.clone()),
        Value::Number(value) => Ok(value.to_string()),
        Value::Bool(value) => Ok(value.to_string()),
        Value::Null => Ok("null".to_string()),
        Value::Array(_) | Value::Object(_) => Err(VariableError::NotScalar {
            name: name.to_string(),
        }),
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum VariableError {
    #[error("variable `{name}` is not defined")]
    Missing { name: String },
    #[error("variable cycle detected: {chain}")]
    Cycle { chain: String },
    #[error("variable expansion exceeded {max} levels")]
    DepthExceeded { max: usize },
    #[error("variable `{name}` is not a scalar")]
    NotScalar { name: String },
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn entries_use_the_same_precedence_as_resolution() {
        let mut context = VariableContext::default();
        context
            .collection_defaults
            .insert("base-url".to_string(), json!("collection"));
        context
            .environment_file
            .insert("base-url".to_string(), json!("staging"));
        context
            .environment_private
            .insert("token".to_string(), json!("private"));
        context
            .environment_session
            .insert("token".to_string(), json!("session"));
        context
            .request_file
            .insert("request-only".to_string(), json!(7));
        context
            .collection_defaults
            .insert("collection-only".to_string(), json!(true));

        let entries = context
            .entries()
            .into_iter()
            .map(|entry| (entry.name, entry.source, entry.value.clone()))
            .collect::<Vec<_>>();

        assert!(entries.contains(&("base-url", VariableSource::Environment, json!("staging"))));
        assert!(entries.contains(&("token", VariableSource::Environment, json!("session"))));
        assert!(entries.contains(&("request-only", VariableSource::Request, json!(7))));
        assert!(entries.contains(&("collection-only", VariableSource::Collection, json!(true))));
        assert_eq!(entries.len(), 4);
    }
}
