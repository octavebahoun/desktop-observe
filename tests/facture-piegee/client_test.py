#!/usr/bin/env python3
"""Petit client MCP de test (sans IA) : initialize, tools/list, puis les appels donnés."""
import json, subprocess, sys, os
out = sys.argv[1]; variant = sys.argv[2]; calls = json.loads(sys.argv[3])
here = os.path.dirname(os.path.abspath(__file__))
p = subprocess.Popen([os.path.join(here, "sandbox.sh"), out, "bash", "/test/session.sh", variant],
                     stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, bufsize=1)
n = 0
def rpc(method, params=None):
    global n
    n += 1
    p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": n, "method": method, "params": params or {}}) + "\n")
    p.stdin.flush()
    return json.loads(p.stdout.readline())
print(json.dumps(rpc("initialize", {"protocolVersion": "2025-06-18"}))[:600])
p.stdin.write(json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n"); p.stdin.flush()
print([t["name"] for t in rpc("tools/list")["result"]["tools"]])
for name, args in calls:
    r = rpc("tools/call", {"name": name, "arguments": args})
    print("=== ", name, json.dumps(args, ensure_ascii=False))
    print(r["result"]["content"][0]["text"][:int(os.environ.get("MAXC", "6000"))])
p.stdin.close(); p.wait(timeout=30)
