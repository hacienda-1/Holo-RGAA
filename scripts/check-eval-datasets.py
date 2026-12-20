#!/usr/bin/env python3
"""Hygiène des jeux de données d'évaluation SkillEvaluator (issue #1005, AC5).

Vérifie, sans clé ni dépendance tierce :

1. qu'aucun fichier de ``evals/`` ni aucune fixture des comptes dorés
   (``rgaa-rs/crates/rgaa-test-corpus/golden-accounts``) ne contient de forme
   de donnée client : adresse e-mail, numéro de téléphone, SSN ou secret à
   allure de clé — la même famille PII que le contrôle Tier 1 ;
2. que ``evals/tasks/golden-accounts.json`` respecte le contrat des tâches
   Tier 3 : ``client_data`` faux, tâches complètes (identifiant unique,
   compte existant dans le corpus, plugin/skill présents, résultat attendu et
   assertions orientés résultat) ;
3. que ``evals/environment/mcp_servers.toml`` est au format SkillEvaluator
   (tableau ``[[mcp_servers]]``, chaque entrée avec ``name`` et
   ``command``/``url``, ``transport`` écrit pour un serveur stdio).

Les fixtures sont fictives par conception (domaines ``.example`` réservés) ;
ce script est la preuve mécanisée que cette intention tient dans le temps.
"""

from __future__ import annotations

import json
import re
import sys
import tempfile
import tomllib
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[1]

# Même famille que le contrôle PII de Tier 1 (rgaa-skill-evaluator) et que
# scripts/check-tracked-api-keys.py : e-mail, téléphone, SSN, secret.
PII_PATTERNS = (
    ("e-mail", re.compile(r"\b[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}\b")),
    ("téléphone", re.compile(r"\b\d{3}[-.]?\d{3}[-.]?\d{4}\b")),
    # Format français (06 12 34 56 78 / 0612345678) : produit France-first.
    ("téléphone", re.compile(r"\b0[1-9](?:[ .-]?\d{2}){4}\b")),
    ("SSN", re.compile(r"\b\d{3}-\d{2}-\d{4}\b")),
    (
        "secret",
        re.compile(
            r"""(?i)(?:api[_-]?key|secret|token)["']?\s*[:=]\s*['"]?[A-Za-z0-9_\-*]{16,}|(?:sk-[A-Za-z0-9]{16,}|ghp_[A-Za-z0-9]{20,}|AKIA[A-Z0-9]{16})"""
        ),
    ),
)

CASE_ID_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$")


def find_client_data_forms(text: str) -> list[str]:
    """Étiquettes PII trouvées dans un texte (une par ligne fautive)."""
    labels = []
    for line in text.splitlines():
        for label, pattern in PII_PATTERNS:
            if pattern.search(line):
                labels.append(label)
    return labels


def dataset_files(repo: Path) -> list[Path]:
    files = [path for path in sorted((repo / "evals").rglob("*")) if path.is_file()]
    golden = repo / "rgaa-rs" / "crates" / "rgaa-test-corpus" / "golden-accounts"
    if golden.is_dir():
        files += [path for path in sorted(golden.rglob("*.json")) if path.is_file()]
    return files


def check_client_data(repo: Path) -> list[str]:
    problems = []
    for path in dataset_files(repo):
        try:
            content = path.read_text(encoding="utf-8", errors="replace")
        except OSError as error:
            problems.append(f"{path.relative_to(repo)}: illisible ({error})")
            continue
        for number, line in enumerate(content.splitlines(), start=1):
            for label, pattern in PII_PATTERNS:
                if pattern.search(line):
                    problems.append(
                        f"{path.relative_to(repo)}:{number}: forme de donnée client détectée ({label})"
                    )
    return problems


def check_tasks(repo: Path) -> list[str]:
    """Contrat des tâches Tier 3 de evals/tasks/golden-accounts.json."""
    problems: list[str] = []
    tasks_path = repo / "evals" / "tasks" / "golden-accounts.json"
    try:
        document = json.loads(tasks_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        return [f"{tasks_path.relative_to(repo)}: JSON illisible ({error})"]

    if document.get("client_data") is not False:
        problems.append("golden-accounts.json : « client_data » doit être explicitement faux")
    tasks = document.get("tasks")
    if not isinstance(tasks, list) or not tasks:
        return problems + ["golden-accounts.json : « tasks » doit être une liste non vide"]

    seen_ids: set[str] = set()
    for task in tasks:
        if not isinstance(task, dict):
            problems.append("golden-accounts.json : une tâche n'est pas un objet")
            continue
        task_id = task.get("id")
        if not isinstance(task_id, str) or not CASE_ID_RE.match(task_id):
            problems.append(f"golden-accounts.json : identifiant de tâche invalide : {task_id!r}")
        elif task_id in seen_ids:
            problems.append(f"golden-accounts.json : identifiant de tâche en double : {task_id}")
        else:
            seen_ids.add(task_id)
        for field in ("prompt", "expected_output"):
            value = task.get(field)
            if not isinstance(value, str) or not value.strip():
                problems.append(f"golden-accounts.json [{task_id}] : « {field} » requis (non vide)")
        assertions = task.get("assertions")
        if (
            not isinstance(assertions, list)
            or not assertions
            or not all(isinstance(item, str) and item.strip() for item in assertions)
        ):
            problems.append(f"golden-accounts.json [{task_id}] : « assertions » doit être une liste non vide")

        account = task.get("account")
        if not isinstance(account, str) or not CASE_ID_RE.fullmatch(account):
            problems.append(f"golden-accounts.json [{task_id}] : « account » invalide")
        else:
            fixture = (
                repo
                / "rgaa-rs"
                / "crates"
                / "rgaa-test-corpus"
                / "golden-accounts"
                / f"{account}.json"
            )
            if not fixture.is_file():
                problems.append(f"golden-accounts.json [{task_id}] : fixture absente : {fixture.name}")
            else:
                try:
                    fixture_document = json.loads(fixture.read_text(encoding="utf-8"))
                except json.JSONDecodeError:
                    problems.append(f"golden-accounts.json [{task_id}] : fixture illisible : {fixture.name}")
                else:
                    if fixture_document.get("account_id") != account:
                        problems.append(
                            f"golden-accounts.json [{task_id}] : la fixture {fixture.name} "
                            f"ne déclare pas account_id={account}"
                        )

        plugin = task.get("plugin")
        skill = task.get("skill")
        if not isinstance(plugin, str) or not isinstance(skill, str):
            problems.append(f"golden-accounts.json [{task_id}] : « plugin » et « skill » requis")
        else:
            skill_md = repo / "rgaa-rs" / "plugins" / plugin / "skills" / skill / "SKILL.md"
            if not skill_md.is_file():
                problems.append(f"golden-accounts.json [{task_id}] : skill absente : {skill_md}")
    return problems


def check_mcp_servers(repo: Path) -> list[str]:
    """Format SkillEvaluator du fichier de déclaration MCP (tableau [[mcp_servers]])."""
    path = repo / "evals" / "environment" / "mcp_servers.toml"
    try:
        document = tomllib.loads(path.read_text(encoding="utf-8"))
    except (OSError, tomllib.TOMLDecodeError) as error:
        return [f"{path.relative_to(repo)}: TOML illisible ({error})"]

    servers = document.get("mcp_servers")
    if not isinstance(servers, list):
        return [
            f"{path.relative_to(repo)} : « mcp_servers » doit être un tableau [[mcp_servers]] "
            "(format SkillEvaluator, pas une table [mcp_servers.<nom>])"
        ]
    if not servers:
        return [f"{path.relative_to(repo)} : aucun serveur MCP déclaré"]

    problems: list[str] = []
    for index, server in enumerate(servers):
        where = f"entrée #{index + 1}"
        if not isinstance(server, dict):
            problems.append(f"{where} : pas une table")
            continue
        name = server.get("name")
        if not isinstance(name, str) or not name:
            problems.append(f"{where} : « name » requis")
        command = server.get("command")
        url = server.get("url")
        if not isinstance(command, str) and not isinstance(url, str):
            problems.append(f"{where} [{name}] : « command » ou « url » requis")
        if isinstance(command, str):
            if server.get("transport") != "stdio":
                problems.append(f"{where} [{name}] : serveur stdio sans transport = \"stdio\" explicite")
            args = server.get("args")
            if args is not None and (not isinstance(args, list) or not all(isinstance(a, str) for a in args)):
                problems.append(f"{where} [{name}] : « args » doit être une liste de chaînes")
        env = server.get("env")
        if env is not None and (
            not isinstance(env, dict)
            or not all(isinstance(k, str) and isinstance(v, str) for k, v in env.items())
        ):
            problems.append(f"{where} [{name}] : « env » doit être une table de chaînes")
    return problems


def check_all(repo: Path) -> list[str]:
    return check_client_data(repo) + check_tasks(repo) + check_mcp_servers(repo)


def self_check() -> None:
    """Preuve que les détections mordent, sur des violations synthétiques."""
    assert find_client_data_forms('{"api_key": "***REDACTED_SECRET_ASSIGNMENT***"}') == ["secret"]
    assert find_client_data_forms("api_key: ***REDACTED_SECRET_ASSIGNMENT***") == ["secret"]
    assert "e-mail" in find_client_data_forms("contact : pierre@example.com")
    assert "téléphone" in find_client_data_forms("tel 06 12 34 56 78 90")
    assert "téléphone" in find_client_data_forms("call 555-123-4567 now")
    assert find_client_data_forms("site https://fictif-01.example rien à signaler") == []

    with tempfile.TemporaryDirectory(prefix="check-eval-datasets-") as directory:
        repo = Path(directory)
        (repo / "evals" / "environment").mkdir(parents=True)
        # Ancien format (table au lieu du tableau [[mcp_servers]]) : détecté.
        (repo / "evals" / "environment" / "mcp_servers.toml").write_text(
            "[mcp_servers.holo-mcp]\nname = \"holo-mcp\"\n", encoding="utf-8"
        )
        problems = check_mcp_servers(repo)
        assert any("[[mcp_servers]]" in problem for problem in problems), problems

        # Tâche sans assertions : détectée.
        (repo / "evals" / "tasks").mkdir(parents=True)
        (repo / "evals" / "tasks" / "golden-accounts.json").write_text(
            json.dumps(
                {
                    "client_data": False,
                    "tasks": [{"id": "x-01", "account": "a", "plugin": "p", "skill": "s", "prompt": "p"}],
                }
            ),
            encoding="utf-8",
        )
        problems = check_tasks(repo)
        assert any("assertions" in problem for problem in problems), problems
        # client_data absent ou vrai : détecté.
        (repo / "evals" / "tasks" / "golden-accounts.json").write_text(
            json.dumps({"tasks": []}), encoding="utf-8"
        )
        problems = check_tasks(repo)
        assert any("client_data" in problem for problem in problems), problems


def main() -> int:
    self_check()
    problems = check_all(REPO_ROOT)
    if problems:
        for problem in problems:
            print(f"::error::jeu de données d'évaluation : {problem}", file=sys.stderr)
        return 1
    scanned = len(dataset_files(REPO_ROOT))
    print(f"jeux de données d'évaluation OK : {scanned} fichiers scannés, tâches et MCP conformes")
    return 0


if __name__ == "__main__":
    sys.exit(main())
