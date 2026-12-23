use std::process::Command;

#[test]
#[cfg(feature = "mcp-fixture")]
fn binary_serves_mcp_and_rejects_uninitialized_calls() {
    use serde_json::{Value, json};
    use std::io::{BufRead, BufReader, Write};
    use std::process::Stdio;
    let mut child = Command::new(env!("CARGO_BIN_EXE_agent-watch-git"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    for (request, expected) in [
        (
            json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
            "error",
        ),
        (
            json!({"jsonrpc":"2.0","id":2,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{"elicitation":{"form":{}}}}}),
            "result",
        ),
    ] {
        writeln!(input, "{request}").unwrap();
        input.flush().unwrap();
        let mut line = String::new();
        output.read_line(&mut line).unwrap();
        let response: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(response["id"], request["id"]);
        assert!(response.get(expected).is_some());
    }
    drop(input);
    assert!(child.wait().unwrap().success());
}

#[test]
fn reports_embedded_source_version() {
    let output = Command::new(env!("CARGO_BIN_EXE_agent-watch-git"))
        .arg("--version")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().trim(),
        concat!("agent-watch-git ", env!("CARGO_PKG_VERSION"))
    );
}
