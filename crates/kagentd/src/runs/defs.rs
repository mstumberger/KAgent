//! The owner's definitions as files (workflows.md section 12): list with what the form needs, read, create, replace, duplicate and
//! delete, over `<config>/workflows`. Only the owner's routes call these; every write is checked by the engine's own validator and
//! read back before it is trusted.

use std::path::PathBuf;

use axum::http::StatusCode;
use kagent_core::agent::children::{CoderLauncher, CoderMode};
use kagent_core::workflow::{emit, roles, shipped, Definition, Kind};
use serde_json::{json, Value};

use super::Runs;
use crate::server::{bad_request, not_found, HttpError};

const MAX_BODY: usize = 64 * 1024;

fn conflict(msg: impl Into<String>) -> HttpError {
    HttpError(StatusCode::CONFLICT, "conflict", msg.into())
}

/// A name that is safe as a file name: the rule of the definitions, checked before a path is built.
pub fn check_name(name: &str) -> Result<(), HttpError> {
    if kagent_core::workflow::definition::valid_name(name) {
        Ok(())
    } else {
        Err(bad_request("name: lower case letters, digits and hyphens, at most 64, starting with a letter or digit"))
    }
}

impl Runs {
    fn path(&self, name: &str) -> Result<PathBuf, HttpError> {
        check_name(name)?;
        Ok(self.dir.join(format!("{name}.yaml")))
    }

    /// What the form chooses a worker from: the subagent profiles that exist now and the coding agent profiles with their mode.
    pub fn workers(&self) -> Value {
        let mut subagent: Vec<String> = self.profiles.profiles().iter().map(|p| p.name.clone()).collect();
        for role in [roles::PLANNER, roles::IMPLEMENTER, roles::REVIEWER] {
            if !subagent.iter().any(|n| n == role) {
                subagent.push(role.to_string());
            }
        }
        let coder: Vec<Value> = self.coders.profiles().iter().map(|p| json!({"name": p.name, "mode": if p.mode == CoderMode::Plan { "plan" } else { "edit" }})).collect();
        json!({"subagent": subagent, "coder": coder})
    }

    /// One definition: it is shipped or the owner's. A file that is not valid is a 404 that says why.
    pub fn definition(&self, name: &str) -> Result<(Definition, bool), HttpError> {
        let path = self.path(name)?;
        let (defs, invalid) = self.workflows();
        if let Some((d, shipped)) = defs.into_iter().find(|(d, _)| d.name == name) {
            return Ok((d, shipped));
        }
        let why = invalid.iter().find(|i| i.file == format!("{name}.yaml")).map(|i| format!(" (the file {} is not valid: {})", path.display(), i.reason)).unwrap_or_default();
        Err(not_found(format!("no workflow '{name}'{why}")))
    }

    /// The text of the file of an own definition.
    pub fn yaml(&self, name: &str) -> String {
        self.definition(name).ok().and_then(|(d, _)| emit::to_yaml(&d).ok()).unwrap_or_default()
    }

    fn parse_body(&self, body: &Value) -> Result<Definition, HttpError> {
        if body.to_string().len() > MAX_BODY {
            return Err(bad_request("the definition is over 64 KB"));
        }
        let object = body.as_object().ok_or_else(|| bad_request("expected {definition: {name, description, steps}}"))?;
        if let Some(extra) = object.keys().find(|k| !matches!(k.as_str(), "definition" | "name")) {
            return Err(bad_request(format!("unknown field `{extra}`, expected `definition`")));
        }
        let value = object.get("definition").ok_or_else(|| bad_request("expected {definition: {name, description, steps}}"))?;
        let known = self.known();
        emit::from_json(value, &*known).map_err(bad_request)
    }

    /// Check, emit, read back, compare, write atomically. The caller holds `lock`.
    fn write(&self, def: &Definition) -> Result<(), HttpError> {
        let known = self.known();
        def.check(&*known).map_err(bad_request)?;
        let text = emit::to_yaml(def).map_err(bad_request)?;
        let back = Definition::parse(&text, &def.name, &*known).map_err(|e| HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", format!("the definition could not be written faithfully (nothing was written): {e}")))?;
        if &back != def {
            return Err(HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", "the definition could not be written faithfully (nothing was written)".into()));
        }
        let internal = |e: std::io::Error| HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", format!("the file cannot be written: {e}"));
        std::fs::create_dir_all(&self.dir).map_err(internal)?;
        let path = self.path(&def.name)?;
        let tmp = self.dir.join(format!(".{}.tmp{}", def.name, std::process::id()));
        {
            use std::io::Write;
            use std::os::unix::fs::OpenOptionsExt;
            let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp).map_err(internal)?;
            f.write_all(text.as_bytes()).and_then(|_| f.sync_all()).map_err(internal)?;
        }
        std::fs::rename(&tmp, path).map_err(internal)
    }

    fn taken(&self, name: &str) -> Result<(), HttpError> {
        if shipped::is_shipped(name) {
            return Err(conflict(format!("a shipped workflow has the name '{name}': choose another name")));
        }
        if self.path(name)?.exists() {
            return Err(conflict(format!("a workflow named '{name}' exists already: choose another name, or edit it")));
        }
        Ok(())
    }

    /// POST `/api/workflows`.
    pub fn create(&self, body: &Value) -> Result<Definition, HttpError> {
        let def = self.parse_body(body)?;
        let _guard = self.lock.lock().unwrap();
        self.taken(&def.name)?;
        self.write(&def)?;
        Ok(def)
    }

    /// PUT `/api/workflows/:name`.
    pub fn replace(&self, name: &str, body: &Value) -> Result<Definition, HttpError> {
        check_name(name)?;
        if shipped::is_shipped(name) {
            return Err(self.read_only());
        }
        let def = self.parse_body(body)?;
        if def.name != name {
            return Err(bad_request(format!("name: a workflow keeps its name (`{name}`, not `{}`): duplicate it under the new name and delete this one", def.name)));
        }
        let _guard = self.lock.lock().unwrap();
        if !self.path(name)?.exists() {
            return Err(not_found(format!("no workflow '{name}'")));
        }
        self.write(&def)?;
        Ok(def)
    }

    fn read_only(&self) -> HttpError {
        conflict("shipped workflows are read-only: duplicate it to change it")
    }

    /// POST `/api/workflows/:name/duplicate`.
    pub fn duplicate(&self, name: &str, body: &Value) -> Result<Definition, HttpError> {
        if let Some(extra) = body.as_object().and_then(|o| o.keys().find(|k| k.as_str() != "name")) {
            return Err(bad_request(format!("unknown field `{extra}`, expected `name`")));
        }
        let (mut def, _) = self.definition(name)?;
        let _guard = self.lock.lock().unwrap();
        let wanted = body.get("name").and_then(Value::as_str).map(str::trim).filter(|n| !n.is_empty());
        def.name = match wanted {
            Some(n) => n.to_string(),
            None => self.free_copy_name(name)?,
        };
        check_name(&def.name)?;
        self.taken(&def.name)?;
        self.write(&def)?;
        Ok(def)
    }

    fn free_copy_name(&self, name: &str) -> Result<String, HttpError> {
        for n in 1..100 {
            let suffix = if n == 1 { "-copy".to_string() } else { format!("-copy-{n}") };
            let base: String = name.chars().take(64 - suffix.len()).collect();
            let candidate = format!("{}{suffix}", base.trim_end_matches('-'));
            if !shipped::is_shipped(&candidate) && !self.path(&candidate)?.exists() {
                return Ok(candidate);
            }
        }
        Err(conflict("too many copies: give the copy a name"))
    }

    /// DELETE `/api/workflows/:name`: the file, valid or not.
    pub fn remove(&self, name: &str) -> Result<(), HttpError> {
        check_name(name)?;
        if shipped::is_shipped(name) {
            return Err(self.read_only());
        }
        let _guard = self.lock.lock().unwrap();
        std::fs::remove_file(self.path(name)?).map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { not_found(format!("no workflow '{name}'")) } else { HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", format!("the file cannot be removed: {e}")) })
    }

    /// The profile check of the validator, as the catalog uses it.
    pub fn known(&self) -> Box<dyn Fn(Kind, &str) -> bool + Send + Sync> {
        let (hub, coders) = (self.profiles.clone(), self.coders.clone());
        Box::new(move |kind, p| super::known_profile(&hub, &coders, kind, p))
    }
}

// The schedule of a definition is the tasks module's (workflows.md section 12.4); these two are placeholders until it is wired.
impl Runs {
    pub fn schedule_summary(&self, _name: &str) -> Value {
        Value::Null
    }

    pub fn drop_schedule(&self, _tasks: &crate::tasks::TaskStore, _name: &str) {}
}
