use super::*;
use serde_json::json;
use std::collections::BTreeMap;

fn decode(frame: &Value) -> Result<Message, LinesCodecError> {
    let mut buf = BytesMut::from(format!("{frame}\n").as_bytes());
    Protocol::default()
        .decode(&mut buf)?
        .ok_or_else(|| invalid("missing frame").into())
}

fn wire(request: Request<'_>) -> Value {
    let mut bytes = BytesMut::new();
    Protocol::default().encode(request, &mut bytes).unwrap();
    assert_eq!(bytes.last(), Some(&b'\n'));
    serde_json::from_slice(&bytes).unwrap()
}

#[test]
fn garbage_between_two_valid_messages_does_not_hide_either_response() {
    let mut buf = BytesMut::from(&b"{\"jsonrpc\":\"2.0\",\"id\":7,\"result\":{}}\ngarbage\n\xff\n{\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{}}\n"[..]);
    let mut codec = Protocol::default();
    for expected in [7, 2] {
        assert!(
            matches!(codec.decode(&mut buf).unwrap(), Some(Message::Response{id,response:Response::Shutdown}) if id==expected)
        );
    }
    assert!(codec.decode(&mut buf).unwrap().is_none());
}

#[test]
fn the_decoder_accepts_four_mib_and_rejects_the_next_byte_even_without_a_newline() {
    let mut buf = BytesMut::from(&b"{\"jsonrpc\":\"2.0\",\"id\":0,\"result\":{}}"[..]);
    buf.resize(MAX_LINE, b' ');
    let mut codec = Protocol::default();
    assert!(codec.decode(&mut buf).unwrap().is_none());
    buf.extend_from_slice(b"\n");
    assert!(codec.decode(&mut buf).unwrap().is_some());
    buf.resize(MAX_LINE + 1, b'x');
    assert!(matches!(
        codec.decode(&mut buf),
        Err(LinesCodecError::MaxLineLengthExceeded)
    ));
}

#[test]
fn negotiation_checks_the_reply_id_and_version_before_issuing_commands() {
    let prefs = BTreeMap::from([("label".into(), json!("Hóa đơn"))]);
    let request = wire(initialize(
        &Host {
            name: "Kestrel".into(),
            version: "1.0.0".into(),
        },
        &Extension {
            id: "dev.test".into(),
            data_dir: "/tmp/test".into(),
        },
        &prefs,
    ));
    assert_eq!(request["params"]["preferences"]["label"], "Hóa đơn");
    assert_eq!(request["method"], "initialize");
    assert_eq!(request["id"], 0);
    let reply = |id, version| {
        decode(&json!({"id":id,"jsonrpc":"2.0","result":{"protocol_version":version,"commands":["search"]}})).unwrap()
    };
    assert!(Session::negotiate(reply(1, 1)).is_err());
    assert!(
        Session::negotiate(reply(0, 2))
            .unwrap_err()
            .to_string()
            .contains("1..=1")
    );
    let mut session = Session::negotiate(reply(0, 1)).unwrap();
    assert_eq!(session.commands, ["search"]);
    let command = wire(
        session
            .command("search", "Tìm hóa đơn", &BTreeMap::new())
            .unwrap(),
    );
    assert_eq!(
        command,
        json!({"jsonrpc":"2.0","id":1,"method":"command.run","params":{"command":"search","query":"Tìm hóa đơn","arguments":{}}})
    );
    assert_eq!(
        wire(session.cancel(1)),
        json!({"jsonrpc":"2.0","method":"$/cancel","params":{"id":1}})
    );
    assert_eq!(
        wire(session.action("search", "row", "copy").unwrap()),
        json!({"jsonrpc":"2.0","id":2,"method":"action.run","params":{"command":"search","item":"row","action":"copy"}})
    );
    assert_eq!(
        wire(session.shutdown().unwrap()),
        json!({"jsonrpc":"2.0","id":3,"method":"shutdown","params":{}})
    );
}

#[test]
fn final_partial_and_replacement_lists_only_materialize_the_first_two_hundred_rows() {
    let mut rows: Vec<_> = (0..10_000)
        .map(|i| json!({"id":i.to_string(),"title":"Hóa đơn"}))
        .collect();
    // This valid JSON cannot deserialize as an Item: reaching it would fail the response.
    rows[9999] = json!(false);
    for frame in [
        json!({"jsonrpc":"2.0","result":{"items":rows},"id":1}),
        json!({"jsonrpc":"2.0","method":"items.partial","params":{"id":1,"items":rows}}),
        json!({"jsonrpc":"2.0","id":1,"result":{"effect":{"items":rows,"kind":"show-items"}}}),
    ] {
        let items = match decode(&frame).unwrap() {
            Message::Response {
                id: 1,
                response: Response::Items(items) | Response::Effect(Effect::ShowItems { items }),
            }
            | Message::Partial { id: 1, items } => items,
            other => panic!("expected list, got {other:?}"),
        };
        assert_eq!(items.as_slice().len(), 200);
        assert_eq!(items.as_slice()[199].id, "199");
        assert_eq!(items.as_slice()[0].title, "Hóa đơn");
    }
}

#[test]
fn duplicate_ids_are_rejected_even_when_the_titles_differ() {
    let frame = json!({"jsonrpc":"2.0","id":7,"result":{"items":[{"id":"a","title":"one"},{"id":"a","title":"two"}]}});
    assert!(
        decode(&frame)
            .unwrap_err()
            .to_string()
            .contains("duplicate result item ID")
    );
}

#[test]
fn errors_preserve_the_request_id_code_and_preference_without_accepting_a_second_outcome() {
    let mut frame = json!({"jsonrpc":"2.0","id":4,"error":{"code":-32001,"message":"Thiếu giá trị","data":{"preference":"api_key"}}});
    assert!(
        matches!(decode(&frame).unwrap(),Message::Response{id:4,response:Response::Error(e)} if e.code == -32001 && e.message=="Thiếu giá trị" && e.data.as_ref().unwrap()["preference"]=="api_key")
    );
    frame["result"] = Value::Null;
    assert!(decode(&frame).is_err());
}
