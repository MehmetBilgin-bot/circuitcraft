use crate::{McpServer, ServerConfig};
use serde_json::{Value, json};

fn req(s: &mut McpServer, id: u64, method: &str, params: Value) -> Value {
    let line =
        json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }).to_string();
    serde_json::from_str(&s.handle_message(&line).unwrap()).unwrap()
}

fn tool(s: &mut McpServer, id: u64, name: &str, args: Value) -> Value {
    req(
        s,
        id,
        "tools/call",
        json!({ "name": name, "arguments": args }),
    )["result"]
        .clone()
}

fn handshake(s: &mut McpServer) -> Value {
    let r = req(
        s,
        1,
        "initialize",
        json!({ "protocolVersion": "2025-06-18", "capabilities": {},
        "clientInfo": { "name": "test", "version": "0" } }),
    );
    assert!(
        s.handle_message(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)
            .is_none()
    );
    r
}

#[test]
fn handshake_and_tool_list() {
    let mut s = McpServer::new(ServerConfig::default());
    let r = handshake(&mut s);
    assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(r["result"]["serverInfo"]["name"], "circuitcraft");
    let tools = req(&mut s, 2, "tools/list", json!({}));
    let names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    for t in [
        "find_commands",
        "call_command",
        "batch",
        "run_script",
        "inspect_design",
        "probe_signals",
        "run_drc_erc",
        "net_topology",
        "screenshot",
        "pending",
        "skill_reference",
    ] {
        assert!(names.contains(&t), "{t}");
    }
}

#[test]
fn end_to_end_rc_over_mcp() {
    let mut s = McpServer::new(ServerConfig::default());
    handshake(&mut s);
    let r = tool(
        &mut s,
        3,
        "call_command",
        json!({ "command": "document.load_example", "params": { "name": "rc_lowpass" } }),
    );
    assert_eq!(r["isError"], false, "{r}");
    let r = tool(
        &mut s,
        4,
        "call_command",
        json!({ "command": "sim.run_tran", "params": { "tstop": 5e-3, "tstep": 1e-5 } }),
    );
    assert_eq!(r["isError"], false, "{r}");
    let r = tool(
        &mut s,
        5,
        "probe_signals",
        json!({ "signals": ["v(out)"], "at": [1e-3] }),
    );
    let v = r["structuredContent"]["values"]["v(out)"][0]
        .as_f64()
        .unwrap();
    assert!((v - 5.0 * (1.0 - (-1.0f64).exp())).abs() < 2e-3, "{v}");
    let r = tool(&mut s, 6, "run_drc_erc", json!({}));
    assert_eq!(r["structuredContent"]["passed"], true, "{r}");
    let r = tool(
        &mut s,
        7,
        "screenshot",
        json!({ "view": "scope", "width": 32, "height": 32 }),
    );
    assert_eq!(r["content"][0]["mimeType"], "image/png");
    let r = tool(
        &mut s,
        8,
        "skill_reference",
        json!({ "name": "design-and-verify" }),
    );
    assert!(
        r["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("tolerance")
    );
}

#[test]
fn protocol_errors_and_sandbox() {
    let mut s = McpServer::new(ServerConfig::default());
    let parse: Value = serde_json::from_str(&s.handle_message("{not json").unwrap()).unwrap();
    assert_eq!(parse["error"]["code"], -32700);
    let batch: Value = serde_json::from_str(&s.handle_message("[1,2]").unwrap()).unwrap();
    assert_eq!(batch["error"]["code"], -32600);
    assert_eq!(
        req(&mut s, 1, "tools/call", json!({ "name": "pending" }))["error"]["code"],
        -32600
    );
    handshake(&mut s);
    assert_eq!(req(&mut s, 2, "nope", json!({}))["error"]["code"], -32601);
    assert_eq!(
        req(
            &mut s,
            3,
            "tools/call",
            json!({ "name": "nope", "arguments": {} })
        )["error"]["code"],
        -32601
    );
    let r = tool(
        &mut s,
        4,
        "call_command",
        json!({ "command": "document.save", "params": { "path": "/tmp/x.json" } }),
    );
    assert_eq!(r["isError"], true);
    assert!(
        r["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("allow-path")
    );
    let r = tool(&mut s, 5, "run_script", json!({ "source": "print(1)" }));
    assert_eq!(r["isError"], true);
}

#[test]
fn sandbox_allows_only_listed_dirs() {
    let dir = std::env::temp_dir().join(format!("cc-mcp-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = McpServer::new(ServerConfig {
        allow_paths: vec![dir.clone()],
    });
    handshake(&mut s);
    let inside = dir.join("d.json");
    let r = tool(
        &mut s,
        2,
        "call_command",
        json!({ "command": "document.save", "params": { "path": inside } }),
    );
    assert_eq!(r["isError"], false, "{r}");
    let escape = dir.join("..").join("escape.json");
    let r = tool(
        &mut s,
        3,
        "call_command",
        json!({ "command": "document.save", "params": { "path": escape } }),
    );
    assert_eq!(r["isError"], true, "{r}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn serve_over_streams() {
    let mut s = McpServer::new(ServerConfig::default());
    let input = concat!(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2099-01-01"}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        "\n",
        "\n",
        r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#,
        "\n"
    );
    let mut out = Vec::new();
    s.serve(input.as_bytes(), &mut out).unwrap();
    let lines: Vec<Value> = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(
        lines[0]["result"]["protocolVersion"],
        crate::SUPPORTED_PROTOCOL_VERSIONS[0]
    );
    assert_eq!(lines[1]["result"], json!({}));
}

#[test]
fn probe_ac_summary_over_mcp() {
    let mut s = McpServer::new(ServerConfig::default());
    handshake(&mut s);
    tool(
        &mut s,
        2,
        "call_command",
        json!({ "command": "document.load_example", "params": { "name": "rc_lowpass" } }),
    );
    let r = tool(
        &mut s,
        3,
        "call_command",
        json!({ "command": "schematic.set_value",
        "params": { "ref": "V1", "params": { "ac_mag": 1 } } }),
    );
    assert_eq!(r["isError"], false, "{r}");
    let r = tool(
        &mut s,
        4,
        "call_command",
        json!({ "command": "sim.run_ac", "params": { "fstart": 1, "fstop": 1e5, "points": 50 } }),
    );
    assert_eq!(r["isError"], false, "{r}");
    let r = tool(
        &mut s,
        5,
        "probe_signals",
        json!({ "analysis": "ac", "signals": ["v(out)"] }),
    );
    let f3 = r["structuredContent"]["values"]["v(out)"]["minus_3db_freq_above_peak"]
        .as_f64()
        .unwrap();
    let fc = 1.0 / (std::f64::consts::TAU * 1e-3);
    assert!((f3 / fc - 1.0).abs() < 0.05, "{f3} vs {fc}");
    let r = tool(
        &mut s,
        6,
        "probe_signals",
        json!({ "analysis": "ac", "signals": ["v(out)"], "at": [fc] }),
    );
    let db = r["structuredContent"]["values"]["v(out)"][0]["mag_db"]
        .as_f64()
        .unwrap();
    assert!((db + 3.01).abs() < 0.05, "{db}");
    let r = tool(&mut s, 7, "probe_signals", json!({ "analysis": "dc" }));
    assert_eq!(r["isError"], true);
    let r = tool(
        &mut s,
        8,
        "screenshot",
        json!({ "view": "bode", "width": 32, "height": 32 }),
    );
    assert_eq!(r["content"][0]["mimeType"], "image/png");
}
