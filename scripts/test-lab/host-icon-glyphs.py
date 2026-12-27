"""Check every reference host glyph against the SVG selected by the native icon picker."""
import json
from pathlib import Path
import re
import subprocess
import xml.etree.ElementTree as ET

root = Path(__file__).resolve().parents[2]
reference = root.parent / "netcatty"
renderer = (reference / "components/hostIconRenderer.tsx").read_text()
table = renderer.split("const HOST_ICON_COMPONENTS = {", 1)[1].split("} as const", 1)[0]
exports = dict(re.findall(r'^\s*"?([\w-]+)"?: (\w+),', table, re.M))
js = """
const React = require("react");
const {renderToStaticMarkup} = require("react-dom/server");
const icons = require("lucide-react");
const names = JSON.parse(process.argv[1]);
const vectors = Object.fromEntries(Object.entries(names).map(([id, name]) =>
  [id, renderToStaticMarkup(React.createElement(icons[name]))]));
process.stdout.write(JSON.stringify(vectors));
"""
original = json.loads(subprocess.check_output(["node", "-e", js, json.dumps(exports)], cwd=reference))
host = re.search(r"^host: (.+)$", subprocess.check_output(["rustc", "-vV"], cwd=root, text=True), re.M)[1]
metadata = json.loads(subprocess.check_output(["cargo", "metadata", "--offline", "--format-version=1",
                                               "--filter-platform", host], cwd=root))
kit = next(Path(p["manifest_path"]).parent for p in metadata["packages"] if p["name"] == "gpui-kit-assets")
source = (root / "app/src/chrome/vault/host_icon.rs").read_text()
variants = dict(re.findall(r'Self::(\w+) => "([\w-]+)",', source.split("fn id(self) -> &'static str {", 1)[1].split("fn label", 1)[0]))
glyphs = dict(re.findall(r"Self::(\w+) => IconName::(\w+),", source))
assert set(variants.values()) == set(original) and len(original) == 20

def shapes(svg):
    attributes = ("viewBox", "fill", "stroke", "stroke-width", "stroke-linejoin", "stroke-linecap")
    return ([svg.get(attr) for attr in attributes],
            [(element.tag, sorted(element.attrib.items())) for element in svg])

for variant, host_id in variants.items():
    file = re.sub(r"(?<!^)([A-Z])", r"-\1", glyphs[variant]).lower() + ".svg"
    path = root / "app/assets/icons" / file
    if not path.exists():
        path = kit / "assets/icons" / file
    assert shapes(ET.fromstring(original[host_id])) == shapes(ET.parse(path).getroot()), (host_id, file)
print("Verified all 20 host glyphs against the original React renderer, including geometry and stroke.")
