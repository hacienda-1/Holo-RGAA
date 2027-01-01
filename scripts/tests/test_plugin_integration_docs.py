"""The integration guide and the Codex example must follow the tool catalogue.

`types/schemas.json` is regenerated from the server by CI, so it is the
reference: a tool published there but absent from the guide, or an example
calling a name the catalogue does not know, is documentation drift (#169).
"""
import json
import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
CATALOGUE = json.loads((ROOT / "types/schemas.json").read_text(encoding="utf-8"))
TOOLS = {t["name"] for t in CATALOGUE["tools"]}
# `aliases` also carries three canonical `a11y.*` tools; the rest are
# `[DEPRECATED] Use <canonical>` legacy names.
CANONICAL = TOOLS | {
    a["name"]
    for a in CATALOGUE["aliases"]
    if not a["description"].startswith("[DEPRECATED]")
}
LEGACY = {a["name"] for a in CATALOGUE["aliases"]} - CANONICAL


class PluginIntegrationDocs(unittest.TestCase):
    def test_guide_lists_every_canonical_tool(self):
        guide = (ROOT / "docs/plugin-integration.md").read_text(encoding="utf-8")
        missing = sorted(n for n in CANONICAL if f"`{n}`" not in guide)
        self.assertEqual(missing, [], "tools missing from docs/plugin-integration.md")

    def test_example_calls_a_canonical_tool(self):
        client = (ROOT / "examples/codex-client/client.mjs").read_text(encoding="utf-8")
        called = set(re.findall(r'name:\s*"([^"]+)"', client))
        self.assertTrue(called, "no tools/call found in client.mjs")
        self.assertEqual(sorted(called - CANONICAL), [], "example calls an unknown or legacy tool")
        self.assertEqual(sorted(called & LEGACY), [])


if __name__ == "__main__":
    unittest.main()
