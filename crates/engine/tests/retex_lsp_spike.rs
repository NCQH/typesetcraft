//! TC04 spike: retex-lsp answers hover and completion from build records, without I/O.
//!
//! The records here are synthetic (the shape a retex build emits), so the test needs no TeX
//! installation; it checks that the server API is usable from the engine's side and what the
//! result looks like, before any adapter is wired into the UI.

use retex_lsp::server::{Input, Output, Server};
use serde_json::{Value, json};

const MAIN: &str = "file:///tmp/retex-lsp-demo/main.tex";
const TEXT: &str = "\\documentclass{article}\n\\begin{document}\n\\section{One}\\label{sec:one}\nSee Section~\\ref{sec:one}.\n\\end{document}\n";

fn message(server: &mut Server, value: Value) -> Vec<Output> {
    server.handle(Input::Message(value))
}

fn response(server: &mut Server, id: u64, method: &str, position: (u32, u32)) -> Value {
    let outputs = message(
        server,
        json!({
            "jsonrpc": "2.0", "id": id, "method": method,
            "params": { "textDocument": { "uri": MAIN }, "position": { "line": position.0, "character": position.1 } },
        }),
    );
    outputs
        .into_iter()
        .find_map(|output| match output {
            Output::Message(message) if message["id"] == id => Some(message["result"].clone()),
            _ => None,
        })
        .unwrap_or(Value::Null)
}

#[test]
fn hover_and_completion_come_from_the_build_records() {
    let mut server = Server::new();
    let outputs = message(
        &mut server,
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "capabilities": {}, "rootUri": "file:///tmp/retex-lsp-demo" } }),
    );
    assert!(outputs.iter().any(|output| matches!(output, Output::Message(message) if message["id"] == 1)));
    message(&mut server, json!({ "jsonrpc": "2.0", "method": "initialized", "params": {} }));
    message(
        &mut server,
        json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": { "textDocument": { "uri": MAIN, "languageId": "latex", "version": 1, "text": TEXT } },
        }),
    );
    let (build, _) = server.start_build(MAIN, Some("file:///tmp/retex-lsp-demo/"));
    server.handle(Input::Records(
        build,
        vec![json!({
            "type": "symbols",
            "files": [],
            "commands": [],
            "environments": [],
            "labels": [{ "name": "sec:one", "number": "1", "page": "1", "title": "One" }],
            "citations": [],
            "bibliography": [],
            "places": [],
        })],
    ));
    server.handle(Input::Finished(build));

    let line = TEXT.lines().nth(3).unwrap();
    let at = line.find("sec:one").unwrap() as u32;
    let hover = response(&mut server, 2, "textDocument/hover", (3, at));
    let markdown = hover["contents"]["value"].as_str().unwrap_or_default();
    assert!(markdown.contains("One") || markdown.contains('1'), "{hover}");

    let after = (line.find("\\ref{").unwrap() + "\\ref{".len()) as u32;
    let completion = response(&mut server, 3, "textDocument/completion", (3, after));
    let labels: Vec<&str> = completion["items"].as_array().into_iter().flatten().filter_map(|item| item["label"].as_str()).collect();
    assert!(labels.contains(&"sec:one"), "{completion}");
}
