"""Tester la négociation MCP et les six outils sur une copie temporaire."""

import asyncio
import json
import tempfile
from pathlib import Path

from classeur_fictif import creer
from mcp import ClientSession, StdioServerParameters
from mcp.client.stdio import stdio_client

plugin = Path(__file__).resolve().parents[1]


async def test():
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "prospects.xlsx"
        creer(path)
        config = json.loads((plugin / ".mcp.json").read_text())["holo-prospection"]
        config["args"] = [
            arg.replace("${CLAUDE_PLUGIN_ROOT}", str(plugin)) for arg in config["args"]
        ]
        server = StdioServerParameters(**config, cwd=tmp)
        async with stdio_client(server) as streams, ClientSession(*streams) as client:
            await client.initialize()
            tools = (await client.list_tools()).tools
            assert len(tools) == 6
            assert {t.name for t in tools if not t.annotations.readOnlyHint} == {
                "consigner",
                "enregistrer_rdv",
            }

            async def call(name, reject=False, **args):
                result = await client.call_tool(name, args)
                assert result.isError == reject, result.content[0].text
                return (
                    [json.loads(x.text) for x in result.content] if not reject else None
                )

            original = path.read_bytes()
            assert len(await call("liste", lot="1")) == 12
            assert (await call("fiche", agence="AG002"))[0]["id"] == "AG002"
            await call("fiche", True, agence="--help")
            assert len(await call("preparer", message="invitation", lot="1")) == 12
            await call(
                "consigner",
                True,
                agence="AG002",
                evenement="invitation",
                confirme=False,
            )
            assert path.read_bytes() == original
            await call(
                "consigner",
                agence="AG002",
                evenement="invitation",
                confirme=True,
                jour="2025-01-06",
            )
            await call("consigner", agence="AG002", evenement="reponse", confirme=True)
            assert "relance" not in (await call("fiche", agence="AG002"))[0]["actions"]
            await call(
                "enregistrer_rdv",
                agence="AG002",
                jour="2027-01-05",
                volume=6,
                connaissait_holo=False,
                decideur_confirme=True,
                confirme=True,
            )
            assert (await call("bilan"))[0]["A"]["places"] == 1
            print("MCP stdio OK — 6 outils, aucun envoi")


asyncio.run(test())
