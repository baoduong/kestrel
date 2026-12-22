#!/usr/bin/python3
import json
import sys
from typing import NoReturn, Union

GREETING = "Xin chào Việt Nam!"
Json = Union[None, bool, int, float, str, list["Json"], dict[str, "Json"]]


def reject_constant(token: str) -> NoReturn:
    # Python otherwise accepts NaN and infinities outside the JSON grammar.
    raise json.JSONDecodeError("Invalid number", token, 0)


def error(code: int, message: str) -> dict[str, Json]:
    return {"error": {"code": code, "message": message}}


def main() -> None:
    for line in sys.stdin.buffer:
        request_id = None
        method = None
        try:
            request: Json = json.loads(line.decode("utf-8"), parse_constant=reject_constant)
        except (json.JSONDecodeError, UnicodeDecodeError, RecursionError):
            body: dict[str, Json] = error(-32700, "Malformed JSON")
        else:
            if (not isinstance(request, dict) or request.get("jsonrpc") != "2.0"
                    or not isinstance(request.get("method"), str)):
                body = error(-32600, "Invalid request")
            elif "id" not in request:
                continue
            elif type(request["id"]) is not int:
                body = error(-32600, "Invalid request")
            else:
                request_id, method = request["id"], request["method"]
                params = request.get("params")
                if method == "shutdown":
                    body = {"result": {}}
                elif method not in ("initialize", "command.run", "action.run"):
                    body = error(-32601, "Unknown method")
                elif not isinstance(params, dict):
                    body = error(-32602, "Invalid parameters")
                elif method == "initialize" and type(params.get("protocol_version")) is int:
                    body = {"result": {"protocol_version": 1, "commands": ["hello"]}}
                elif method == "command.run" and params.get("command") == "hello":
                    item: dict[str, Json] = {"id": "greeting", "title": GREETING, "actions": [
                        {"id": "copy", "title": "Copy", "primary": True}]}
                    body = {"result": {"items": [item]}}
                elif (method == "action.run" and params.get("command") == "hello"
                      and params.get("item") == "greeting" and params.get("action") == "copy"):
                    body = {"result": {"effect": {"kind": "copy-text", "text": GREETING}}}
                else:
                    body = error(-32602, "Invalid parameters")

        response = {"jsonrpc": "2.0", "id": request_id, **body}
        frame = json.dumps(response, ensure_ascii=False, separators=(",", ":"))
        _ = sys.stdout.buffer.write(frame.encode("utf-8") + b"\n")
        _ = sys.stdout.buffer.flush()
        if method == "shutdown":
            return


if __name__ == "__main__":
    main()
