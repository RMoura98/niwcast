#!/usr/bin/env python3
"""Stands in for claude, codex, grok, opencode and agent (Cursor). It runs under the name it is copied to, and calls nothing."""
import json, os, sys, urllib.request

name, args = os.path.basename(sys.argv[0]), sys.argv[1:]


def out(value):
    print(json.dumps(value), flush=True)


def tool(url, bearer):
    """Uses the first tool Niwcast lends."""
    def rpc(method, params):
        body = json.dumps({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).encode()
        headers = {"Content-Type": "application/json", "Accept": "application/json, text/event-stream", "Authorization": bearer}
        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
        return json.load(opener.open(urllib.request.Request(url, body, headers), timeout=30))["result"]
    rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": name, "version": "1"}})
    first = rpc("tools/list", {})["tools"][0]["name"]
    return rpc("tools/call", {"name": first, "arguments": {"text": "from " + name}})["content"][0]["text"]


if args == ["--version"]:
    print({"claude": "2.1.0 (Claude Code)", "opencode": "2.0.1"}.get(name, name + " 1.2.3"))
elif name == "claude":
    if args[:2] == ["auth", "status"]:
        out({"loggedIn": True})
    else:
        first = json.loads(sys.stdin.readline())
        if first["type"] == "control_request":
            answers = {
                "initialize": {"models": [{"value": "opus", "displayName": "Opus", "supportedEffortLevels": ["low", "high"]}],
                               "account": {"email": "someone@example.com", "subscriptionType": "max"}},
                "generate_session_title": {"title": "Named by Claude"},
                "get_usage": {"rate_limits_available": True, "subscription_type": "max", "rate_limits": {"five_hour": {"utilization": 42}}},
            }
            out({"type": "control_response", "response": {"request_id": first["request_id"], "response": answers[first["request"]["subtype"]]}})
        else:
            asked = first["message"]["content"][-1]["text"]
            say = lambda delta: out({"type": "stream_event", "event": {"type": "content_block_delta", "delta": delta}})
            say({"type": "thinking_delta", "thinking": "Hmm"})
            path = args[args.index("--mcp-config") + 1]
            text = "effort " + args[args.index("--effort") + 1] if "--effort" in args else "no effort"
            if not path.startswith("{"):
                server = json.load(open(path))["mcpServers"]["niwcast"]
                text = tool(server["url"], server["headers"]["Authorization"])
            say({"type": "text_delta", "text": "Claude says " + text + ("" if "old question" not in asked else ", remembering")})
            out({"type": "result", "subtype": "success", "is_error": False, "usage": {"input_tokens": 3, "output_tokens": 4}})
elif name == "codex":
    if args[-3:] == ["mcp", "list", "--json"]:
        out([{"name": "mine"}])
        sys.exit()
    assert "mcp_servers.mine.enabled=false" in args, "the person's own servers stay out"
    bridge = next((a.split("=", 1)[1].strip("'") for a in args if a.startswith("mcp_servers.niwcast.url=")), None)
    for line in sys.stdin:
        ask = json.loads(line)
        method, tell = ask.get("method"), lambda m, p: out({"method": m, "params": {"threadId": "t", **p}})
        answers = {
            "initialize": {}, "thread/start": {"thread": {"id": "t"}}, "thread/inject_items": {}, "turn/start": {},
            "account/read": {"account": {"type": "chatgpt", "email": "someone@example.com", "planType": "plus"}},
            "model/list": {"data": [{"model": "gpt", "displayName": "GPT", "supportedReasoningEfforts": [{"reasoningEffort": "low"}]}]},
            "account/rateLimits/read": {"rateLimits": {"primary": {"usedPercent": 12, "windowDurationMins": 300}}, "rateLimitResetCredits": {
                "availableCount": 1, "credits": [{"id": "c", "status": "available", "resetType": "codexRateLimits"}]}},
            "account/rateLimitResetCredit/consume": {"outcome": "reset"},
        }
        if "id" in ask and method:
            out({"id": ask["id"], "result": answers[method]})
        if method == "turn/start":
            text = tool(bridge, "Bearer " + os.environ["NIWCAST_MCP_TOKEN"]) if bridge else "nothing"
            tell("item/agentMessage/delta", {"delta": "Codex says " + text})
            tell("turn/completed", {"turn": {"status": "completed"}})
elif name == "grok":
    if args == ["models"]:
        print("Models\n * grok-9 (default)")
    elif args[0] == "--prompt-file":
        asked = open(args[1]).read()
        out({"type": "stream_event", "session_id": "s", "event": {"delta": {"type": "text_delta", "text": "Grok read %d" % len(asked)}}})
        out({"type": "result", "subtype": "success"})
elif name == "agent":
    if args[0] == "status":
        out({"isAuthenticated": True})
    elif args == ["--list-models"]:
        print("composer - Composer")
    else:
        sys.stdin.read()
        out({"type": "assistant", "timestamp_ms": 1, "message": {"content": [{"type": "text", "text": "Cursor here"}]}})
        out({"type": "result", "subtype": "error", "is_error": True, "result": "Out of requests"})
elif name == "opencode":
    if args[0] == "serve":
        from http.server import BaseHTTPRequestHandler, HTTPServer

        class Api(BaseHTTPRequestHandler):
            def log_message(self, *a):
                pass

            def do_GET(self):
                body = {"data": [{"id": "p"}]} if self.path == "/api/plugin" else {
                    "data": [{"providerID": "p", "id": "m", "capabilities": {"input": [], "tools": False}}]}
                body = json.dumps(body).encode()
                self.send_response(200)
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

        import threading
        server = HTTPServer(("127.0.0.1", 0), Api)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        out({"url": "http://127.0.0.1:%d" % server.server_port})
        sys.stdin.read()
    elif args[0] == "run":
        sys.stdin.read()
        out({"type": "text", "sessionID": "s", "part": {"text": "Open answer"}})
