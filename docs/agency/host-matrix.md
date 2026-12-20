# Holo Agency acceptance host matrix

This matrix describes the local, single-agency acceptance target. The scripted ledger is `scripts/agency/acceptance.sh`; it writes a deterministic fixture-only record and does not contact providers or claim product steps passed. Run it from the repository root with `scripts/agency/acceptance.sh [output.json]`.

| Host | Windows | Apple Silicon | Automated evidence | Manual steps |
|---|---|---|---|---|
| Claude Code | Supported target | Supported target | Plugin install checks and fixture scenario after #1018 | Install the published Holo Agency plugin; approve the local `rgaa-mcp` command; verify the host exposes its tools. |
| Codex | Supported target | Supported target | MCP contract checks and fixture scenario after #1018 | Add the local MCP server in Codex settings; approve the server; verify the tool list. |
| Claude Desktop | Supported target | Supported target | MCPB/package checks after #1018 | Install the platform package, configure/approve the MCP server, restart Desktop, and verify tools. |

Windows and Apple Silicon credentials, host UI consent, and restart/tool discovery require a human; no credential prompts, client systems, or provider network calls belong in this acceptance run. Use only fake provider fixtures, two synthetic accounts, and dated retained outputs. Record each manual install and consent action in the generated record/reviewer ledger when the product handoff is available.

## Explicit dependency gates

The current `origin/master` does not contain the required implementation. The ledger marks every unavailable product stage `blocked` with its PR requirement; a blocked stage is never a pass. Unblock the associated stages only after these PRs merge: #1015 evidence/account handoff, #1017 account-scoped monitoring, #1014 connectors and consent, #1013 RGESN/SEO inputs, #1016 audit-run contract, #1018 distribution, #1024 SkillEvaluator gates, #1019 report hashes, #1021 operations, #1020 RGESN global run, #1022 RGAA global run, and #1023 SEO global run.

The acceptance record must ultimately retain installation, account setup, consent/provenance, collection periods, RGAA 106-criterion engine plan/findings/coverage/review, separate RGESN and SEO observations (including incomplete reasons), verified evidence identities, brief output, monitoring result, and failures. Account A and B must remain isolated. The acceptance suite must exercise these behaviors at the API/MCP seam with fakes before any platform claim is marked complete.
