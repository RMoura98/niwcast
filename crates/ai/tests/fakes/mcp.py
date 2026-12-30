#!/usr/bin/env python3
"""A tool server on standard input and output."""
import json, os, sys

for line in sys.stdin:
    ask = json.loads(line)
    answers = {
        "initialize": lambda: {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}},
        "tools/list": lambda: {"tools": [{"name": "echo", "description": "Says it back", "inputSchema": {"type": "object"}}]},
        "tools/call": lambda: {"content": [{"type": "text", "text": os.environ["GREETING"] + " " + ask["params"]["arguments"]["text"]}]},
    }
    if "id" in ask:
        print(json.dumps({"jsonrpc": "2.0", "id": ask["id"], "result": answers[ask["method"]]()}), flush=True)
