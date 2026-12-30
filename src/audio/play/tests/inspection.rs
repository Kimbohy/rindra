//! Exercise the real stdio adapter while the private PipeWire test records.
use serde_json::{Value, json};
use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Lines, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

type Replies = Lines<BufReader<ChildStdout>>;

pub(super) struct Client {
    child: Child,
    replies: Replies,
}

impl Client {
    pub fn connect(binary: &OsStr, socket: &str) -> Self {
        let mut child = Command::new(binary)
            .arg(socket)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let replies = BufReader::new(child.stdout.take().unwrap()).lines();
        let mut client = Self { child, replies };
        let init = client.request(
            1,
            "initialize",
            json!({
                "protocolVersion": "2025-11-25", "capabilities": {},
                "clientInfo": {"name": "rindra-test", "version": "1"}
            }),
        );
        assert_eq!(init["result"]["serverInfo"]["name"], "rindra-mcp");
        client.send(json!({"jsonrpc":"2.0", "method":"notifications/initialized"}));
        let list = client.request(2, "tools/list", json!({}));
        let tools = list["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0]["name"], "rindra_status");
        assert_eq!(tools[0]["annotations"]["readOnlyHint"], true);
        client
    }

    fn send(&mut self, request: Value) {
        writeln!(self.child.stdin.as_mut().unwrap(), "{request}").unwrap();
    }

    fn request(&mut self, id: u8, method: &str, params: Value) -> Value {
        self.send(json!({"jsonrpc":"2.0", "id":id, "method":method, "params":params}));
        let line = self.replies.next().unwrap().unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["id"], id);
        reply
    }

    fn status(&mut self, id: u8) -> Value {
        self.request(
            id,
            "tools/call",
            json!({"name":"rindra_status","arguments":{}}),
        )
    }

    pub fn check_held_note(&mut self, console: &mut ChildStdin, lines: &mut Replies) {
        let unknown = self.request(3, "tools/call", json!({"name":"panic","arguments":{}}));
        assert!(unknown["error"].is_object());
        let extra = self.request(
            4,
            "tools/call",
            json!({
                "name":"rindra_status", "arguments":{"command":"quit"}
            }),
        );
        assert_eq!(extra["result"]["isError"], true);
        let reply = self.status(5);
        let remote = &reply["result"]["structuredContent"];
        assert_eq!(remote["instruments"][0]["signal"]["state"], "online");
        assert_eq!(remote["outputs"][0]["bus"], "phones");
        assert!(remote["outputs"][0]["reading"]["peak"]["left_dbfs"].is_number());
        writeln!(console, "status").unwrap();
        let line = lines
            .find_map(|line| {
                let line = line.unwrap();
                line.starts_with('{').then_some(line)
            })
            .unwrap();
        let local: Value = serde_json::from_str(&line).unwrap();
        for field in ["version", "mix", "scenes", "instruments", "outputs"] {
            assert_eq!(local[field], remote[field], "{field}");
        }
        println!("PASS read-only MCP discovery, rejected commands and held note match the CLI");
    }

    pub fn kill(&mut self) {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
    }

    pub fn check_revocation(&mut self, console: &mut ChildStdin, lines: &mut Replies) {
        let reply = self.status(3);
        let status = &reply["result"]["structuredContent"];
        assert_eq!(status["instruments"][0]["signal"]["state"], "offline");
        assert_eq!(status["outputs"][0]["reading"]["muted"], true);
        writeln!(console, "inspect off").unwrap();
        assert!(lines.any(|line| line.unwrap() == "Inspection off"));
        let denied = self.status(4);
        assert_eq!(denied["result"]["isError"], true);
        assert!(denied["result"].get("structuredContent").is_none());
        drop(self.child.stdin.take());
        assert!(self.child.wait().unwrap().success());
        println!("PASS MCP reconnect, mute, revocation and clean client shutdown");
    }
}
