"""Install a release MCPB in isolation and exercise its stdio server."""

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import zipfile

suffix = ".exe" if sys.platform == "win32" else ""
with tempfile.TemporaryDirectory() as directory:
    root = Path(directory)
    binaries = {f"bin/{name}{suffix}" for name in ("rgaa-mcp", "obscura", "obscura-worker")}
    with zipfile.ZipFile(sys.argv[1]) as package:
        assert sorted(package.namelist()) == sorted({"manifest.json", *binaries})
        package.extractall(root)
    for binary in binaries:
        (root / binary).chmod(0o755)
    manifest = json.loads((root / "manifest.json").read_text(encoding="utf-8"))
    config = manifest["server"]["mcp_config"]
    config.update(config["platform_overrides"].get(sys.platform, {}))
    values = {"import_dir": "sources", "output_dir": "output", "model": "smoke"}
    for key in ("import_dir", "output_dir"):
        folder = root / values[key]
        folder.mkdir()
        values[key] = str(folder)
    env = os.environ.copy()
    for key, value in config["env"].items():
        for name, field in manifest["user_config"].items():
            value = value.replace("${user_config." + name + "}", values.get(name, field.get("default", "")))
        env[key] = value.replace("${__dirname}", directory)
    command = Path(config["command"].replace("${__dirname}", directory))
    assert command == root / manifest["server"]["entry_point"] == root / f"bin/rgaa-mcp{suffix}"
    assert Path(env["RGAA_OBSCURA_BIN"]) == root / f"bin/obscura{suffix}"
    assert env["RGAA_SOURCE_MAP_ROOTS"] == values["import_dir"]
    assert env["RGAA_OUTPUT_DIR"] == values["output_dir"]
    with subprocess.Popen([command], cwd=root, env=env, stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, text=True, encoding="utf-8") as server:
        try:
            def send(**message):
                print(json.dumps({"jsonrpc": "2.0", **message}), file=server.stdin, flush=True)

            send(id=1, method="initialize", params={
                "protocolVersion": "2025-06-18", "capabilities": {},
                "clientInfo": {"name": "smoke", "version": "1"},
            })
            assert "tools" in json.loads(server.stdout.readline())["result"]["capabilities"]
            send(method="notifications/initialized")
            send(id=2, method="tools/list", params={})
            assert json.loads(server.stdout.readline())["result"]["tools"]
        finally:
            server.kill()
