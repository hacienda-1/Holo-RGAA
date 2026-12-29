# RGAA CLI Reference

The `rgaa-cli` binary provides a command-line interface for running RGAA accessibility audits, generating reports, and verifying compliance.

## Installation

```bash
cargo install --path crates/rgaa-cli
```

Or use the pre-built binary from the [release page](https://github.com/jamon8888/Holo-RGAA/releases).

## Global Flags

| Flag | Description |
|------|-------------|
| `--config <PATH>` | Path to config file (default: `.rgaa/config.yaml`) |
| `--output <PATH>` | Write output to file instead of stdout |
| `--format <FORMAT>` | Output format: `json`, `markdown`, `sarif`, `junit` |

## Commands

### `rgaa audit analyze`

Run an RGAA accessibility audit against a URL or configured profile.

```bash
rgaa audit analyze [OPTIONS]
```

**Options:**

| Flag | Description | Default |
|------|-------------|---------|
| `--url <URL>` | URL to audit | - |
| `--profile <NAME>` | Name of a configured URL profile | - |
| `--format <FORMAT>` | Output format: `json`, `table`, `html` | `json` |
| `--verbose` | Enable detailed progress output | false |

**Examples:**

```bash
# Audit a single URL
rgaa audit analyze --url https://example.test

# Use a configured profile
rgaa audit analyze --profile production

# Table output with verbose progress
rgaa audit analyze --url https://example.test --format table --verbose

# Save output to file
rgaa audit analyze --url https://example.test --output results.json
```

**Exit Codes:**

- `0`: Audit completed successfully
- `1`: Audit ran but is incomplete (some criteria undecided); a report is still written
- `2`: Invalid input
- `3`: Execution error (network, browser, etc.)

---

### `rgaa audit igt`

Run a guided accessibility test (interactive browser automation).

```bash
rgaa audit igt --test <TEST_NAME> [OPTIONS]
```

**Options:**

| Flag | Description |
|------|-------------|
| `--test <TEST>` | Name of the guided test to run |
| `--config <PATH>` | Path to config file |

**Example:**

```bash
rgaa audit igt --test keyboard-navigation
```

---

### `rgaa audit verify`

Verify remediation proposals by running them through the remediation engine.

```bash
rgaa audit verify --issues <PATH> [OPTIONS]
```

**Options:**

| Flag | Description |
|------|-------------|
| `--issues <PATH>` | Path to JSON file containing remediation issues |
| `--output <PATH>` | Write output to file |

**Example:**

```bash
rgaa audit verify --issues remediation-issues.json --output verification.txt
```

---

### `rgaa audit report`

Render an audit bundle as a formatted report.

```bash
rgaa audit report [OPTIONS]
```

**Options:**

| Flag | Description |
|------|-------------|
| `--input <BUNDLE>` | Path to audit bundle JSON file |
| `--format <FORMAT>` | Report format: `json`, `markdown`, `sarif`, `junit`, `html` |
| `--output <PATH>` | Write output to file |

`--input` is required. Reports are rendered from a local bundle; there is no
storage-backed `--audit-id` loader.

**Examples:**

```bash
# Generate HTML report
rgaa audit report --input bundle.json --format html --output report.html

# Generate SARIF for GitHub Code Scanning
rgaa audit report --input bundle.json --format sarif --output results.sarif
```

---

### `rgaa audit policy`

Check compliance against configured policy thresholds.

```bash
rgaa audit policy --input <BUNDLE> [OPTIONS]
```

**Exit Codes:**

- `0`: Compliant
- `1`: Non-compliant

**Example:**

```bash
rgaa audit policy --input audit-bundle.json
# Output: compliance 85.50% (minimum 80.00%): PASS
```

---

### `rgaa audit migrate`

Copy every audit of the Local store (`~/.rgaa/audits.db`) to the configured Instance (ADR 0009, slice 4). The migration is explicit and never automatic.

```bash
RGAA_INSTANCE_URL=https://instance.example RGAA_INSTANCE_API_KEY=… rgaa audit migrate [--output <FILE>]
```

- Each audit keeps its own ID. The Local store is read, never modified or deleted.
- An audit already present with the same content counts as migrated, so the command can be run again after an interruption.
- An audit whose ID exists on the Instance with different content is reported `conflit` and is not overwritten.
- Each sent audit is read back from the Instance and compared with the Local copy before it is reported `migre`.
- **Quota:** each upload is a `POST /v1/audits` and counts as one FullAudit against the Instance quota. Identical audits already on the Instance require no POST.

The report is a JSON array with one line per audit: `audit_id`, `issue` (`migre`, `conflit` or `echec`) and, when not migrated, `cause`.

**Exit Codes:**

- `0`: Every audit migrated
- `1`: At least one audit in conflict or failed

---

## Configuration File

`.rgaa/config.yaml`:

```yaml
url_profiles:
  default:
    url: https://example.test
  production:
    url: https://myapp.com

viewport_profiles:
  desktop:
    width: 1280
    height: 720
  mobile:
    width: 375
    height: 667

policy:
  min_compliance: 80.0
  required_criteria:
    - "1.1"
    - "5.1"

guided_tests:
  - keyboard-navigation
  - focus-visibility
```

---

## Output Formats

### JSON

```json
{
  "audit_id": "aud_abc123",
  "url": "https://example.test",
  "taux_global": 85.5,
  "coverage_percent": 92.3,
  "etat_conformite": "partielle",
  "passed": 45,
  "failed": 8,
  "na": 53,
  "total_criteria": 106,
  "pages": [...]
}
```

### SARIF / JUnit XML

For CI integration.

### HTML

Styled report suitable for sharing.

---

## Environment Variables

The CLI loads a `.env` file from the working directory (or any parent) at
startup; variables already set in the real environment win. See
[`.env.example`](../../../.env.example) for the full list.

| Variable | Description |
|----------|-------------|
| `RGAA_LLM_PROVIDER` | LLM provider (`myia`, `holo3` legacy, `openai`, `groq`, `ollama`, `custom`, ...); defaults to `myia` |
| `RGAA_LLM_MODEL` | Model identifier sent to the provider; MyIA defaults to `swift-1.5-27b` and accepts `qwen3.6-35b-a3b` |
| `RGAA_LLM_API_KEY` | API key; the provider's native variable (`MYIA_API_KEY`, ...) also works |
| `RGAA_LLM_MODEL_TACTICAL` / `RGAA_LLM_MODEL_REASONING` | Per-tier model overrides |
| `RGAA_EVIDENCE_DIR` | Override evidence directory |
| `OBSCURA_BIN` | Path to Obscura browser binary |

---

## Error Handling

| Exit Code | Type | Description |
|-----------|------|-------------|
| `0` | Success | Operation completed successfully |
| `1` | Policy Failure / Incomplete Audit | Compliance check failed, or `audit analyze` produced a partial result (report still written) |
| `2` | Invalid Input | User-provided parameters are invalid |
| `3` | Execution Error | System-level failure |
