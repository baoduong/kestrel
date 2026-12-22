use std::io::{self, BufRead, Write};

use serde_json::{Value, json};

const GREETING: &str = "Xin chào Việt Nam!";

fn integer(value: &Value) -> bool {
    value
        .as_number()
        .is_some_and(|n| !n.as_str().contains(['.', 'e', 'E']))
}

fn error(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

fn main() -> io::Result<()> {
    let mut stdout = io::stdout().lock();
    for line in io::stdin().lock().split(b'\n') {
        let mut shutdown = false;
        let response = match serde_json::from_slice::<Value>(&line?) {
            Err(_) => error(&Value::Null, -32700, "Malformed JSON"),
            Ok(req) if req["jsonrpc"] != "2.0" || !req["method"].is_string() => {
                error(&Value::Null, -32600, "Invalid request")
            }
            Ok(req) if req.get("id").is_none() => continue,
            Ok(req) if !integer(&req["id"]) => error(&Value::Null, -32600, "Invalid request"),
            Ok(req) => {
                let id = &req["id"];
                let params = &req["params"];
                let result = match req["method"].as_str() {
                    Some("initialize") if integer(&params["protocol_version"]) => {
                        Ok(json!({"protocol_version":1,"commands":["hello"]}))
                    }
                    Some("command.run") if params["command"] == "hello" => Ok(json!({"items":[{
                        "id":"greeting","title":GREETING,
                        "actions":[{"id":"copy","title":"Copy","primary":true}]
                    }]})),
                    Some("action.run")
                        if params["command"] == "hello"
                            && params["item"] == "greeting"
                            && params["action"] == "copy" =>
                    {
                        Ok(json!({"effect":{"kind":"copy-text","text":GREETING}}))
                    }
                    Some("shutdown") => {
                        shutdown = true;
                        Ok(json!({}))
                    }
                    Some("initialize" | "command.run" | "action.run") => {
                        Err((-32602, "Invalid parameters"))
                    }
                    _ => Err((-32601, "Unknown method")),
                };
                match result {
                    Ok(value) => json!({"jsonrpc":"2.0","id":id,"result":value}),
                    Err((code, message)) => error(id, code, message),
                }
            }
        };
        writeln!(stdout, "{response}")?;
        stdout.flush()?;
        if shutdown {
            break;
        }
    }
    Ok(())
}
