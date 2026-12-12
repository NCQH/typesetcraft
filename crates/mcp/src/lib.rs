//! A small read-only MCP server over stdio: project information, file listing and literal
//! search. Newline-delimited JSON-RPC, as the stdio transport specifies; nothing is written
//! anywhere and no shell or network tool is exposed.

use std::io::{BufRead, Write};

use serde_json::{Value, json};
use typesetcraft_project::Project;

const PROTOCOL_VERSION: &str = "2025-06-18";

pub fn handle(project: &Project, request: &Value) -> Option<Value> {
    let id = request.get("id").cloned();
    let method = request.get("method").and_then(Value::as_str).unwrap_or_default();
    // Notifications carry no id and get no response.
    let id = id?;
    let result = match method {
        "initialize" => Ok(json!({
            "protocolVersion": request.pointer("/params/protocolVersion").and_then(Value::as_str).unwrap_or(PROTOCOL_VERSION),
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "typesetcraft", "version": env!("CARGO_PKG_VERSION") },
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools() })),
        "tools/call" => call(project, request.pointer("/params").unwrap_or(&Value::Null)),
        other => Err((-32601, format!("unknown method {other}"))),
    };
    Some(match result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err((code, message)) => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }),
    })
}

fn tools() -> Vec<Value> {
    vec![
        json!({
            "name": "project_info",
            "description": "Root, main document, engine and file counts for the open project.",
            "inputSchema": { "type": "object", "properties": {} },
        }),
        json!({
            "name": "list_files",
            "description": "Project-relative source and asset paths.",
            "inputSchema": { "type": "object", "properties": {} },
        }),
        json!({
            "name": "search",
            "description": "Literal, read-only search across the project's source files.",
            "inputSchema": {
                "type": "object",
                "properties": { "query": { "type": "string" } },
                "required": ["query"],
            },
        }),
        json!({
            "name": "diagnostics",
            "description": "Diagnostics from the last build's log; it never starts a build.",
            "inputSchema": { "type": "object", "properties": {} },
        }),
    ]
}

fn call(project: &Project, params: &Value) -> Result<Value, (i32, String)> {
    let name = params.get("name").and_then(Value::as_str).unwrap_or_default();
    let arguments = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
    let text = match name {
        "project_info" => Ok(json!({
            "root": project.root(),
            "main": project.main_relative(),
            "engine": project.config().engine().map(|engine| format!("{engine:?}")),
            "files": project.files().len(),
        })),
        "list_files" => Ok(json!(project.files().iter().map(|file| &file.relative).collect::<Vec<_>>())),
        "search" => {
            let query = arguments.get("query").and_then(Value::as_str).unwrap_or_default();
            if query.is_empty() {
                return Ok(content("enter a non-empty query", true));
            }
            let mut hits = Vec::new();
            for file in project.files().iter().filter(|file| file.kind.is_text()) {
                let Ok(text) = project.read_text(&file.path) else { continue };
                for (index, line) in text.lines().enumerate() {
                    if line.contains(query) {
                        hits.push(json!({ "file": file.relative, "line": index + 1 }));
                        if hits.len() >= 200 {
                            break;
                        }
                    }
                }
                if hits.len() >= 200 {
                    break;
                }
            }
            Ok(json!(hits))
        }
        "diagnostics" => {
            let artifacts = typesetcraft_build::artifact_paths(project).map_err(|error| (-32603, error.to_string()))?;
            let log = std::fs::read_to_string(&artifacts.log_path).unwrap_or_default();
            let bibliography = std::fs::read_to_string(&artifacts.bibliography_log_path).ok();
            let mut diagnostics =
                if project.is_typst() { typesetcraft_log::parse_typst(&log, project.root()) } else { typesetcraft_log::parse(&log, project.root()) };
            if let Some(text) = bibliography {
                diagnostics.extend(typesetcraft_log::parse_bibliography(&text, typesetcraft_log::Source::Bibtex));
            }
            Ok(json!({ "log": artifacts.log_path, "diagnostics": diagnostics }))
        }
        other => Err((-32602, format!("unknown tool {other}"))),
    }?;
    Ok(content(&text.to_string(), false))
}

fn content(text: &str, is_error: bool) -> Value {
    json!({ "content": [{ "type": "text", "text": text }], "isError": is_error })
}

/// Serve newline-delimited JSON-RPC until stdin closes. Only responses go to `out`.
pub fn serve(project: &Project, input: impl BufRead, mut out: impl Write) -> std::io::Result<()> {
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let response = match serde_json::from_str::<Value>(&line) {
            Ok(request) => handle(project, &request),
            Err(_) => Some(json!({ "jsonrpc": "2.0", "id": Value::Null, "error": { "code": -32700, "message": "parse error" } })),
        };
        if let Some(response) = response {
            writeln!(out, "{response}")?;
            out.flush()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn serves_initialize_tools_and_read_only_calls() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("main.tex"), "\\documentclass{article}\nneedle here\n").unwrap();
        std::fs::write(root.path().join("main.log"), "! Undefined control sequence.\nl.2 \\foo\n").unwrap();
        let project = Project::open(root.path()).unwrap();
        let input = Cursor::new(
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-06-18\"}}\n\
             {\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n\
             {\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\"}\n\
             {\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{\"name\":\"search\",\"arguments\":{\"query\":\"needle\"}}}\n\
             {\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"tools/call\",\"params\":{\"name\":\"diagnostics\"}}\n\
             not json\n",
        );
        let mut output = Vec::new();
        serve(&project, input, &mut output).unwrap();
        let text = String::from_utf8(output).unwrap();
        let lines: Vec<Value> = text.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        assert_eq!(lines.len(), 5, "{text}");
        assert_eq!(lines[0]["result"]["serverInfo"]["name"], "typesetcraft");
        assert_eq!(lines[1]["result"]["tools"].as_array().unwrap().len(), 4);
        let hits = lines[2]["result"]["content"][0]["text"].as_str().unwrap();
        assert!(hits.contains("main.tex") && hits.contains("2"), "{hits}");
        let diagnostics = lines[3]["result"]["content"][0]["text"].as_str().unwrap();
        assert!(diagnostics.contains("Undefined control sequence"), "{diagnostics}");
        assert_eq!(lines[4]["error"]["code"], -32700);
    }
}
