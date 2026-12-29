"""在一个合成的 0.1 数据文件夹里造一条 0.1 的外部 Agent 连接（格式照 next/crates/dr-mcp/tests/support/v1.rs）。
用法：python3 v1_mcp.py <0.1 文件夹> legacy|local <假的家目录> <可执行文件>   →  打印连接文件
没有 libraries.json 就写一份（legacy 归账号 synthetic-subject-a，local 归本机）。"""
import hashlib, json, os, subprocess, sys
from pathlib import Path
base, library, home, command = Path(sys.argv[1]), sys.argv[2], Path(sys.argv[3]), sys.argv[4]
sha = lambda s: hashlib.sha256(s.encode()).hexdigest()
def private(path, text): path.write_text(text); path.chmod(0o600)
base.mkdir(parents=True, exist_ok=True)
if not (base / "libraries.json").exists():
    (base / "libraries.json").write_text(json.dumps({"version": 1, "active": "local", "libraries": {
        "legacy": {"owner": {"kind": "account", "subject": "synthetic-subject-a"}}, "local": {"owner": {"kind": "local"}}}}, indent=2))
folder = (base if library == "legacy" else base / "libraries" / library) / "mcp"
folder.mkdir(parents=True, exist_ok=True); folder.chmod(0o700)
socket = folder / "bridge.sock"
if len(os.fsencode(socket)) > 103:
    cache = subprocess.check_output(["getconf", "DARWIN_USER_CACHE_DIR"], text=True).strip().rstrip("/")
    socket = Path(cache) / "drifting-mcp" / f"{sha(str(folder))[:16]}.sock"
ident, token, name = sha(f"synthetic-connection-{folder}"), sha(f"synthetic-token-{folder}"), "drifting_" + sha(str(folder))[:16]
config, file = home / ".claude.json", folder / f"connection-{ident}.json"
private(folder / "grants.json", json.dumps({"version": 1, "grants": [{"id": ident, "name": "Synthetic agent",
    "installation": {"client": "claude_code", "configPath": str(config), "serverName": name}, "tokenHash": sha(token)}]}))
private(file, json.dumps({"version": 1, "socketPath": str(socket), "connectionId": ident, "token": token}))
root = json.loads(config.read_text()) if config.exists() else {}
root.setdefault("mcpServers", {})[name] = {"type": "stdio", "command": command, "args": ["--mcp", "--connection", str(file)]}
home.mkdir(parents=True, exist_ok=True); private(config, json.dumps(root, indent=2) + "\n")
print(file)
