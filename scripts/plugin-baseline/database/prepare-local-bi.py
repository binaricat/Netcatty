"""Build the local Qwen test profile from a pinned model on a disposable Ollama server."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import urllib.request

root = Path(__file__).resolve().parents[3]
port = int(os.environ["NETCATTY_TEST_LOCAL_QWEN_PORT"])
if not 1 <= port <= 65535:
    raise ValueError("invalid local model port")
host = f"127.0.0.1:{port}"
if os.environ.get("OLLAMA_HOST") != host or os.environ.get("OLLAMA_NO_CLOUD") != "1":
    raise RuntimeError("Use the dedicated offline test server")
with urllib.request.urlopen(f"http://{host}/api/tags", timeout=5) as response:
    models = json.load(response)["models"]
base = next(m for m in models if m["name"] == "qwen3:1.7b")
if base["digest"] != "8f68893c685c3ddff2aa3fffce2aa60a30bb2da65ca488b61fff134a4d1730e7":
    raise ValueError("unexpected model version")
if any(m["name"].startswith("netcatty-qa:") for m in models):
    raise ValueError("Use a fresh instance to avoid replacing an existing model")

# Force the stock template's non-thinking branch for streamed tool use.
# Leave the tool list, prompts, function arguments and answer up to the app and model.
template = subprocess.check_output(["ollama", "show", "qwen3:1.7b", "--template"], text=True)
switch = "{{ if and $.IsThinkSet (not $.Think) -}}"
if template.count(switch) != 1:
    raise RuntimeError("unexpected template")
settings = "FROM qwen3:1.7b\nPARAMETER temperature 0\nPARAMETER seed 6\n"
contents = settings + 'TEMPLATE """' + template.replace(switch, "{{ if true -}}") + '"""\n'
print("Profile SHA-256", hashlib.sha256(contents.encode()).hexdigest())
with tempfile.TemporaryDirectory(dir=root / "target/plugin-baseline") as directory:
    file = Path(directory) / "Modelfile"
    file.write_text(contents)
    subprocess.run(["ollama", "create", "netcatty-qa", "-f", file], check=True)
