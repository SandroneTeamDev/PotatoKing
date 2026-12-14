use crate::models::ToolSchema;
use crate::types::AccessLevel;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolEffect {
    Read,
    Write,
    Execute,
}

#[derive(Clone)]
pub struct ToolContext {
    pub worktree: String,
}

pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub parameters: Value,
    pub effect: ToolEffect,
    pub run: fn(&Value, &ToolContext) -> Result<Value, String>,
}

pub struct ToolRegistry {
    access_level: AccessLevel,
    tools: HashMap<String, ToolDefinition>,
}

impl ToolRegistry {
    pub fn new(access_level: AccessLevel) -> Self {
        Self { access_level, tools: HashMap::new() }
    }

    pub fn register(&mut self, tool: ToolDefinition) {
        self.tools.insert(tool.name.clone(), tool);
    }

    pub fn names(&self) -> Vec<String> {
        self.schemas().into_iter().map(|schema| schema.name).collect()
    }

    pub fn schemas(&self) -> Vec<ToolSchema> {
        self.tools
            .values()
            .filter(|tool| self.allowed(tool))
            .map(|tool| ToolSchema {
                name: tool.name.clone(),
                description: tool.description.clone(),
                parameters: tool.parameters.clone(),
            })
            .collect()
    }

    pub fn allowed(&self, tool: &ToolDefinition) -> bool {
        match self.access_level {
            AccessLevel::Full => true,
            AccessLevel::Plan => false,
            AccessLevel::View => tool.effect == ToolEffect::Read,
            AccessLevel::WorkspaceWrite => {
                tool.effect == ToolEffect::Read || tool.effect == ToolEffect::Write
            }
        }
    }

    pub fn execute(
        &self,
        name: &str,
        args: &Value,
        ctx: &ToolContext,
    ) -> Result<Value, String> {
        let tool = self.tools.get(name).ok_or_else(|| format!("Unknown tool: {name}"))?;
        if !self.allowed(tool) {
            return Err(format!("Tool denied by {:?} access: {name}", self.access_level));
        }
        (tool.run)(args, ctx)
    }
}

fn resolve_root(ctx: &ToolContext) -> Result<PathBuf, String> {
    if ctx.worktree.is_empty() {
        return Err("no worktree bound to this tool call".to_string());
    }
    let raw = PathBuf::from(&ctx.worktree);
    match std::fs::canonicalize(&raw) {
        Ok(path) => Ok(path),
        Err(_) => {
            let absolute = if raw.is_absolute() {
                raw
            } else {
                std::env::current_dir().map(|dir| dir.join(&raw)).unwrap_or(raw)
            };
            Ok(normalize(&absolute))
        }
    }
}

fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn resolve_inside(root: &Path, target: &Value) -> Result<PathBuf, String> {
    let raw = target.as_str().unwrap_or("");
    if raw.is_empty() || raw.contains('\0') {
        return Err("path is required".to_string());
    }
    let candidate = if Path::new(raw).is_absolute() {
        normalize(Path::new(raw))
    } else {
        normalize(&root.join(raw))
    };
    if candidate != root && !candidate.starts_with(root) {
        return Err(format!("path escapes worktree: {raw}"));
    }
    Ok(candidate)
}

fn arg_str<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str)
}

fn relative_path(root: &Path, target: &Path) -> String {
    target
        .strip_prefix(root)
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| target.to_string_lossy().to_string())
}

const MAX_READ_BYTES: u64 = 256 * 1024;
const MAX_OUTPUT_CHARS: usize = 64 * 1024;
const DEFAULT_TIMEOUT_MS: u64 = 120_000;
const MAX_TIMEOUT_MS: u64 = 600_000;

fn truncate(value: &str) -> String {
    if value.chars().count() > MAX_OUTPUT_CHARS {
        let head: String = value.chars().take(MAX_OUTPUT_CHARS).collect();
        format!("{head}\n[truncated {} chars]", value.chars().count() - MAX_OUTPUT_CHARS)
    } else {
        value.to_string()
    }
}

fn read_file(args: &Value, ctx: &ToolContext) -> Result<Value, String> {
    let root = resolve_root(ctx)?;
    let path = resolve_inside(&root, args.get("path").unwrap_or(&Value::Null))?;
    let meta = std::fs::metadata(&path).map_err(|error| error.to_string())?;
    if !meta.is_file() {
        return Err(format!("not a file: {}", arg_str(args, "path").unwrap_or("")));
    }
    let bytes = std::fs::read(&path).map_err(|error| error.to_string())?;
    let slice = &bytes[..bytes.len().min(MAX_READ_BYTES as usize)];
    Ok(json!({
        "path": relative_path(&root, &path),
        "content": String::from_utf8_lossy(slice),
        "bytes": bytes.len(),
        "truncated": bytes.len() > MAX_READ_BYTES as usize,
    }))
}

fn list_directory(args: &Value, ctx: &ToolContext) -> Result<Value, String> {
    let root = resolve_root(ctx)?;
    let raw = arg_str(args, "path").unwrap_or(".").to_string();
    let raw = if raw.is_empty() { ".".to_string() } else { raw };
    let dir = resolve_inside(&root, &Value::String(raw))?;
    let meta = std::fs::metadata(&dir).map_err(|error| error.to_string())?;
    if !meta.is_dir() {
        return Err(format!("not a directory: {}", arg_str(args, "path").unwrap_or("")));
    }
    let mut entries: Vec<Value> = Vec::new();
    for entry in std::fs::read_dir(&dir).map_err(|error| error.to_string())? {
        let Ok(entry) = entry else { continue };
        let kind = entry.file_type().map(|t| {
            if t.is_dir() {
                "dir"
            } else if t.is_file() {
                "file"
            } else {
                "other"
            }
        });
        entries.push(json!({
            "name": entry.file_name().to_string_lossy(),
            "type": kind.unwrap_or("other"),
        }));
    }
    entries.sort_by(|a, b| {
        a["name"].as_str().unwrap_or("").cmp(b["name"].as_str().unwrap_or(""))
    });
    Ok(json!({
        "path": if relative_path(&root, &dir).is_empty() { ".".to_string() } else { relative_path(&root, &dir) },
        "entries": entries,
    }))
}

fn write_file(args: &Value, ctx: &ToolContext) -> Result<Value, String> {
    let root = resolve_root(ctx)?;
    let path = resolve_inside(&root, args.get("path").unwrap_or(&Value::Null))?;
    let content = arg_str(args, "content").unwrap_or("");
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    std::fs::write(&path, content).map_err(|error| error.to_string())?;
    Ok(json!({
        "path": relative_path(&root, &path),
        "bytes": content.len(),
    }))
}

fn delete_file(args: &Value, ctx: &ToolContext) -> Result<Value, String> {
    let root = resolve_root(ctx)?;
    let target = resolve_inside(&root, args.get("path").unwrap_or(&Value::Null))?;
    if target == root {
        return Err("refusing to delete the worktree root".to_string());
    }
    let meta = std::fs::symlink_metadata(&target).map_err(|error| error.to_string())?;
    if meta.is_dir() {
        std::fs::remove_dir_all(&target).map_err(|error| error.to_string())?;
    } else {
        std::fs::remove_file(&target).map_err(|error| error.to_string())?;
    }
    Ok(json!({ "path": relative_path(&root, &target), "deleted": true }))
}

fn terminal(args: &Value, ctx: &ToolContext) -> Result<Value, String> {
    let root = resolve_root(ctx)?;
    let command = arg_str(args, "command").unwrap_or("");
    if command.trim().is_empty() {
        return Err("command is required".to_string());
    }
    let requested = args
        .get("timeoutMs")
        .and_then(Value::as_u64)
        .filter(|value| *value > 0)
        .unwrap_or(DEFAULT_TIMEOUT_MS);
    let timeout = requested.min(MAX_TIMEOUT_MS);

    let mut child = std::process::Command::new("sh")
        .arg("-lc")
        .arg(command)
        .current_dir(&root)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|error| error.to_string())?;

    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout);
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if std::time::Instant::now() > deadline {
                    let _ = child.kill();
                    timed_out = true;
                    break None;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(_) => break None,
        }
    };
    let output = child.wait_with_output().map_err(|error| error.to_string())?;
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    let exit_code: Value = if timed_out {
        Value::Null
    } else {
        status.and_then(|s| s.code()).map(|code| json!(code)).unwrap_or(Value::Null)
    };
    Ok(json!({
        "command": command,
        "cwd": root.to_string_lossy(),
        "exitCode": exit_code,
        "stdout": truncate(&stdout),
        "stderr": truncate(&stderr),
    }))
}

fn start_tool(args: &Value, _ctx: &ToolContext) -> Result<Value, String> {
    Ok(json!({ "started": true, "tool": arg_str(args, "tool").unwrap_or("") }))
}

fn stop_tool(args: &Value, _ctx: &ToolContext) -> Result<Value, String> {
    Ok(json!({ "stopped": true, "id": arg_str(args, "id").unwrap_or("") }))
}

pub fn builtin_tools() -> Vec<ToolDefinition> {
    vec![
        ToolDefinition {
            name: "read_file".to_string(),
            description: "Read a UTF-8 text file inside the worker worktree".to_string(),
            parameters: json!({
                "type": "object",
                "properties": { "path": { "type": "string", "description": "Path relative to the worktree" } },
                "required": ["path"]
            }),
            effect: ToolEffect::Read,
            run: read_file,
        },
        ToolDefinition {
            name: "list_directory".to_string(),
            description: "List entries of a directory inside the worker worktree".to_string(),
            parameters: json!({
                "type": "object",
                "properties": { "path": { "type": "string", "description": "Directory relative to the worktree" } },
                "required": ["path"]
            }),
            effect: ToolEffect::Read,
            run: list_directory,
        },
        ToolDefinition {
            name: "write_file".to_string(),
            description: "Write UTF-8 text to a file inside the worker worktree".to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Path relative to the worktree" },
                    "content": { "type": "string", "description": "Full file content" }
                },
                "required": ["path", "content"]
            }),
            effect: ToolEffect::Write,
            run: write_file,
        },
        ToolDefinition {
            name: "delete_file".to_string(),
            description: "Delete a file or directory inside the worker worktree".to_string(),
            parameters: json!({
                "type": "object",
                "properties": { "path": { "type": "string", "description": "Path relative to the worktree" } },
                "required": ["path"]
            }),
            effect: ToolEffect::Write,
            run: delete_file,
        },
        ToolDefinition {
            name: "terminal".to_string(),
            description: "Run a shell command inside the worker worktree".to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "command": { "type": "string", "description": "Shell command to run" },
                    "timeoutMs": { "type": "number", "description": "Timeout in milliseconds" }
                },
                "required": ["command"]
            }),
            effect: ToolEffect::Execute,
            run: terminal,
        },
        ToolDefinition {
            name: "start".to_string(),
            description: "Start a background tool without blocking the foreground conversation".to_string(),
            parameters: json!({
                "type": "object",
                "properties": { "tool": { "type": "string" }, "args": { "type": "object" } },
                "required": ["tool", "args"]
            }),
            effect: ToolEffect::Execute,
            run: start_tool,
        },
        ToolDefinition {
            name: "stop".to_string(),
            description: "Stop a background tool by id".to_string(),
            parameters: json!({
                "type": "object",
                "properties": { "id": { "type": "string" } },
                "required": ["id"]
            }),
            effect: ToolEffect::Execute,
            run: stop_tool,
        },
    ]
}
