use crate::collection::{Collection, Environment, Request, Variable};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

pub(super) fn environment_references(environment: &Environment) -> BTreeSet<String> {
    variable_references(&environment.variables)
}

pub(super) fn variable_references(variables: &[Variable]) -> BTreeSet<String> {
    let mut references = BTreeSet::new();
    for variable in variables {
        if variable.disabled || variable.secret {
            continue;
        }
        if let Some(value) = &variable.value {
            collect_value_references(value, &mut references);
        }
    }
    references
}

pub(super) fn variables_with_references(variables: &[Variable]) -> BTreeSet<String> {
    variables
        .iter()
        .filter(|variable| !variable.disabled && !variable.secret)
        .filter(|variable| {
            variable
                .value
                .as_ref()
                .is_some_and(|value| !value_references(value).is_empty())
        })
        .map(|variable| variable.name.clone())
        .collect()
}

pub(super) fn request_references(
    collection: &Collection,
    environment: Option<&Environment>,
    request: &Request,
) -> BTreeSet<String> {
    let mut references = BTreeSet::new();

    collect_variables(&collection.defaults.variables, &mut references);
    collect_headers(&collection.defaults.headers, &mut references);
    collect_optional_value(collection.defaults.auth.as_ref(), &mut references);
    collect_optional_value(collection.defaults.settings.as_ref(), &mut references);

    if let Some(environment) = environment {
        collect_variables(&environment.variables, &mut references);
    }

    if let Some(url) = &request.url {
        collect_text_references(url, &mut references);
    }
    collect_headers(&request.headers, &mut references);
    collect_variables(&request.variables, &mut references);
    for param in &request.params {
        if !param.disabled {
            collect_text_references(&param.name, &mut references);
            collect_text_references(&param.value, &mut references);
        }
    }
    collect_optional_value(request.body.as_ref(), &mut references);
    collect_optional_value(request.auth.as_ref(), &mut references);
    collect_optional_value(request.settings.as_ref(), &mut references);
    references
}

pub(super) fn value_references(value: &Value) -> BTreeSet<String> {
    let mut references = BTreeSet::new();
    collect_value_references(value, &mut references);
    references
}

pub(super) fn load_referenced(root: &Path, names: &BTreeSet<String>) -> BTreeMap<String, Value> {
    if names.is_empty() {
        return BTreeMap::new();
    }

    let path = root.join(".env");
    let Ok(metadata) = fs::symlink_metadata(&path) else {
        return BTreeMap::new();
    };
    if !metadata.file_type().is_file() {
        return BTreeMap::new();
    }
    let Ok(source) = fs::read_to_string(path) else {
        return BTreeMap::new();
    };

    parse_dotenv(&source, names)
        .into_iter()
        .map(|(name, value)| (name, Value::String(value)))
        .collect()
}

fn collect_variables(variables: &[Variable], references: &mut BTreeSet<String>) {
    for variable in variables {
        if variable.disabled || variable.secret {
            continue;
        }
        if let Some(value) = &variable.value {
            collect_value_references(value, references);
        }
    }
}

fn collect_headers(headers: &[crate::collection::Header], references: &mut BTreeSet<String>) {
    for header in headers {
        if !header.disabled {
            collect_text_references(&header.value, references);
        }
    }
}

fn collect_optional_value(value: Option<&Value>, references: &mut BTreeSet<String>) {
    if let Some(value) = value {
        collect_value_references(value, references);
    }
}

fn collect_value_references(value: &Value, references: &mut BTreeSet<String>) {
    match value {
        Value::String(text) => collect_text_references(text, references),
        Value::Array(values) => {
            for value in values {
                collect_value_references(value, references);
            }
        }
        Value::Object(values) => {
            for value in values.values() {
                collect_value_references(value, references);
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

fn collect_text_references(text: &str, references: &mut BTreeSet<String>) {
    let mut remaining = text;
    while let Some(open) = remaining.find("{{") {
        let after_open = &remaining[open + 2..];
        let Some(close) = after_open.find("}}") else {
            break;
        };
        let placeholder = after_open[..close].trim();
        if let Some(name) = placeholder.strip_prefix("process.env.")
            && valid_name(name)
        {
            references.insert(name.to_string());
        }
        remaining = &after_open[close + 2..];
    }
}

fn parse_dotenv(source: &str, names: &BTreeSet<String>) -> BTreeMap<String, String> {
    let mut values = BTreeMap::new();
    for (line_number, line) in source.lines().enumerate() {
        let line = if line_number == 0 {
            line.strip_prefix('\u{feff}').unwrap_or(line)
        } else {
            line
        };
        if let Some((name, value)) = parse_assignment(line)
            && names.contains(&name)
        {
            values.insert(name, value);
        }
    }
    values
}

fn parse_assignment(line: &str) -> Option<(String, String)> {
    let mut line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    if let Some(exported) = line.strip_prefix("export ") {
        line = exported.trim_start();
    }

    let (name, raw_value) = line.split_once('=')?;
    let name = name.trim();
    if !valid_name(name) {
        return None;
    }
    let value = parse_value(raw_value.trim_start())?;
    Some((name.to_string(), value))
}

fn valid_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_')
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

fn parse_value(raw_value: &str) -> Option<String> {
    let value = raw_value.trim_start();
    let Some(quote) = value.as_bytes().first().copied() else {
        return Some(String::new());
    };
    if quote != b'\'' && quote != b'"' {
        let value_end = value
            .char_indices()
            .find_map(|(index, character)| {
                (character == '#'
                    && index > 0
                    && value[..index]
                        .chars()
                        .next_back()
                        .is_some_and(char::is_whitespace))
                .then_some(index)
            })
            .unwrap_or(value.len());
        return Some(value[..value_end].trim_end().to_string());
    }

    let mut output = String::new();
    let mut characters = value[1..].char_indices().peekable();
    while let Some((offset, character)) = characters.next() {
        if character == quote as char {
            let trailing = &value[1 + offset + character.len_utf8()..];
            if trailing.trim().is_empty() || trailing.trim_start().starts_with('#') {
                return Some(output);
            }
            return None;
        }
        if quote == b'"' && character == '\\' {
            let (_, escaped) = characters.next()?;
            output.push(match escaped {
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                '"' => '"',
                '\\' => '\\',
                other => other,
            });
        } else {
            output.push(character);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_only_referenced_dotenv_values_and_handles_common_quoting() {
        let names = BTreeSet::from([
            "SIMPLE".to_string(),
            "QUOTED".to_string(),
            "EXPORTED".to_string(),
        ]);
        let parsed = parse_dotenv(
            "SIMPLE=plain # comment\nQUOTED=\"value # kept\" # comment\nexport EXPORTED='one=two'\nUNUSED=hidden\n",
            &names,
        );

        assert_eq!(parsed.get("SIMPLE"), Some(&"plain".to_string()));
        assert_eq!(parsed.get("QUOTED"), Some(&"value # kept".to_string()));
        assert_eq!(parsed.get("EXPORTED"), Some(&"one=two".to_string()));
        assert_eq!(parsed.len(), 3);
    }

    #[test]
    fn process_env_references_require_explicit_interpolation_placeholders() {
        let mut references = BTreeSet::new();
        collect_text_references(
            "{{process.env.GOOD_NAME}} process.env.BARE {{process.env.BAD.NAME}}",
            &mut references,
        );

        assert_eq!(references, BTreeSet::from(["GOOD_NAME".to_string()]));
    }
}
