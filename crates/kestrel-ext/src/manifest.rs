use std::{
    collections::HashSet,
    fmt, fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub schema_version: i64,
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: Option<String>,
    pub author: Option<String>,
    pub homepage: Option<String>,
    pub icon: Option<PathBuf>,
    pub executable: PathBuf,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub commands: Vec<Command>,
    #[serde(default)]
    pub preferences: Vec<Preference>,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Command {
    pub id: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub mode: Mode,
    #[serde(default = "default_timeout")]
    pub timeout_ms: i64,
    #[serde(default)]
    pub keywords: Vec<String>,
}

const fn default_timeout() -> i64 {
    2000
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    List,
    Action,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Preference {
    pub id: String,
    pub title: String,
    pub description: Option<String>,
    #[serde(rename = "type")]
    pub kind: Kind,
    #[serde(default)]
    pub required: bool,
    pub default: Option<DefaultValue>,
    pub values: Option<Vec<String>>,
    pub min: Option<i64>,
    pub max: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    String,
    Integer,
    Boolean,
    Enum,
    Path,
    Secret,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum DefaultValue {
    Text(String),
    Integer(i64),
    Boolean(bool),
}

#[derive(Debug)]
pub struct InvalidField {
    pub field: String,
    pub reason: String,
}

fn invalid(field: impl Into<String>, reason: impl Into<String>) -> InvalidField {
    InvalidField {
        field: field.into(),
        reason: reason.into(),
    }
}

impl fmt::Display for InvalidField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.field, self.reason)
    }
}
impl std::error::Error for InvalidField {}

fn segment(id: &str, separator: u8) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == separator)
}

fn resolve(root: &Path, path: &Path, field: &str) -> Result<PathBuf, InvalidField> {
    if path.is_absolute() {
        return Err(invalid(field, "expected a relative path"));
    }
    let resolved = root
        .join(path)
        .canonicalize()
        .map_err(|e| invalid(field, e.to_string()))?;
    if !resolved.starts_with(root) || resolved == root {
        return Err(invalid(field, "path must resolve inside extension root"));
    }
    Ok(resolved)
}

impl Manifest {
    /// # Errors
    /// Reports TOML syntax and field errors. Do not log TOML diagnostics with source excerpts.
    pub fn parse(text: &str) -> Result<Self, toml::de::Error> {
        toml::from_str(text)
    }

    /// # Errors
    /// Names the first invalid field. Filesystem checks describe the installation at validation time.
    pub fn validate(&self, root: &Path) -> Result<(), InvalidField> {
        if !self.id.contains('.') || !self.id.split('.').all(|s| segment(s, b'-')) {
            return Err(invalid("id", "expected lowercase reverse-DNS segments"));
        }
        if self.schema_version != 1 {
            return Err(invalid("schema_version", "supported range is 1..=1"));
        }
        if self.name.is_empty() {
            return Err(invalid("name", "must not be empty"));
        }
        semver::Version::parse(&self.version).map_err(|e| invalid("version", e.to_string()))?;
        if self
            .description
            .as_ref()
            .is_some_and(|s| s.contains(['\r', '\n']))
        {
            return Err(invalid("description", "expected one line"));
        }
        if let Some(url) = &self.homepage
            && !url::Url::parse(url).is_ok_and(|u| matches!(u.scheme(), "http" | "https"))
        {
            return Err(invalid("homepage", "expected an HTTP or HTTPS URL"));
        }
        self.validate_paths(root)?;
        if self.commands.is_empty() {
            return Err(invalid("commands", "at least one command is required"));
        }
        let mut ids = HashSet::new();
        for (i, command) in self.commands.iter().enumerate() {
            if !segment(&command.id, b'-') {
                return Err(invalid(format!("commands[{i}].id"), "expected [a-z0-9-]+"));
            }
            if !ids.insert(&command.id) {
                return Err(invalid(format!("commands[{i}].id"), "duplicate command ID"));
            }
            if !(1..=30000).contains(&command.timeout_ms) {
                return Err(invalid(
                    format!("commands[{i}].timeout_ms"),
                    "expected 1..=30000",
                ));
            }
        }
        ids.clear();
        for (i, pref) in self.preferences.iter().enumerate() {
            let err = |field, reason| invalid(format!("preferences[{i}].{field}"), reason);
            if !segment(&pref.id, b'_') {
                return Err(err("id", "expected [a-z0-9_]+"));
            }
            if !ids.insert(&pref.id) {
                return Err(err("id", "duplicate preference ID"));
            }
            match (&pref.kind, &pref.values) {
                (Kind::Enum, Some(values)) if !values.is_empty() => (),
                (Kind::Enum, _) => return Err(err("values", "enum needs non-empty values")),
                (_, Some(_)) => return Err(err("values", "only allowed for enum preferences")),
                (_, None) => (),
            }
            if pref.kind != Kind::Integer {
                for (field, bound) in [("min", pref.min), ("max", pref.max)] {
                    if bound.is_some() {
                        return Err(err(field, "only allowed for integer preferences"));
                    }
                }
            }
            if pref.min.zip(pref.max).is_some_and(|(a, b)| a > b) {
                return Err(err("min", "must not exceed max"));
            }
            match (&pref.kind, &pref.default) {
                (_, None)
                | (Kind::String | Kind::Path, Some(DefaultValue::Text(_)))
                | (Kind::Boolean, Some(DefaultValue::Boolean(_))) => (),
                (Kind::Integer, Some(DefaultValue::Integer(n)))
                    if pref.min.is_none_or(|v| *n >= v) && pref.max.is_none_or(|v| *n <= v) => {}
                (Kind::Enum, Some(DefaultValue::Text(s)))
                    if pref.values.as_ref().is_some_and(|vs| vs.contains(s)) => {}
                (Kind::Secret, _) => {
                    return Err(err("default", "secret preferences cannot have defaults"));
                }
                (Kind::Integer, Some(DefaultValue::Integer(_))) => {
                    return Err(err("default", "outside declared bounds"));
                }
                (Kind::Enum, Some(DefaultValue::Text(_))) => {
                    return Err(err("default", "not in values"));
                }
                _ => return Err(err("default", "does not match preference type")),
            }
        }
        Ok(())
    }

    fn validate_paths(&self, root: &Path) -> Result<(), InvalidField> {
        let root = root
            .canonicalize()
            .map_err(|e| invalid("executable", e.to_string()))?;
        let exe = fs::metadata(resolve(&root, &self.executable, "executable")?)
            .map_err(|e| invalid("executable", e.to_string()))?;
        if !exe.is_file() || exe.permissions().mode() & 0o111 == 0 {
            return Err(invalid(
                "executable",
                "expected a regular file with an executable bit",
            ));
        }
        if let Some(icon) = &self.icon {
            resolve(&root, icon, "icon")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
