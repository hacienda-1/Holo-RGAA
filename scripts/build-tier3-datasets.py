#!/usr/bin/env python3
"""Construit les jeux de données Tier 3 par skill à partir des comptes dorés.

Source unique : ``evals/tasks/golden-accounts.json`` (tâches fictives, fixtures
du corpus local — aucune donnée client, voir AC5 de l'issue #1005). Pour chaque
tâche, produit dans un répertoire de staging arborescence :

    <staging>/<plugin>-<skill>/
      SKILL.md (+ fichiers de la skill d'origine)
      evals/evals.json        dataset SkillEvaluator (skill_name + evals)
      evals/files/<account>.json   fixture staged dans /workspace/input/

Le résultat est consommé par ``skillevaluator tier3 validate`` (contrat, sans
clé) puis ``skillevaluator tier3 evaluate`` (apport avec/sans skill, clé de
fournisseur) par ``scripts/run-tier3-lift.sh``. Ce script ne fait aucune
hypothèse sur le fournisseur : il écrit le contrat de données, rien d'autre.

Usage::

    python3 scripts/build-tier3-datasets.py --staging "$STAGING"
"""

from __future__ import annotations

import argparse
import json
import re
import shutil
import sys
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[1]


def build_datasets(repo_root: Path, tasks_path: Path, staging: Path) -> list[Path]:
    """Construit un jeu de données par tâche ; retourne les skills staged."""
    document = json.loads(tasks_path.read_text(encoding="utf-8"))
    tasks = document.get("tasks")
    if not isinstance(tasks, list) or not tasks:
        raise ValueError(f"{tasks_path}: « tasks » doit être une liste non vide")

    if staging.exists() and any(staging.iterdir()):
        raise ValueError(f"répertoire de staging non vide : {staging}")
    staging.mkdir(parents=True, exist_ok=True)

    golden_dir = repo_root / "rgaa-rs" / "crates" / "rgaa-test-corpus" / "golden-accounts"
    staged: dict[tuple[str, str], Path] = {}
    seen: set[str] = set()

    for task in tasks:
        task_id = task["id"]
        if task_id in seen:
            raise ValueError(f"identifiant de tâche en double : {task_id}")
        seen.add(task_id)

        plugin, skill = task["plugin"], task["skill"]
        skill_src = repo_root / "rgaa-rs" / "plugins" / plugin / "skills" / skill
        if not (skill_src / "SKILL.md").is_file():
            raise ValueError(f"tâche {task_id}: skill absente : {skill_src}")
        if (skill_src / "evals").exists():
            raise ValueError(
                f"tâche {task_id}: {skill_src} contient déjà un evals/ — les jeux de données "
                "Tier 3 sont construits depuis evals/tasks/golden-accounts.json, pas depuis la skill"
            )

        account = task["account"]
        if not isinstance(account, str) or not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._-]{0,127}", account):
            raise ValueError(f"tâche {task_id}: identifiant de compte invalide : {account!r}")
        fixture = golden_dir / f"{account}.json"
        if not fixture.is_file():
            raise ValueError(f"tâche {task_id}: fixture absente : {fixture}")

        key = (plugin, skill)
        destination = staged.get(key)
        if destination is None:
            destination = staging / f"{plugin}-{skill}"
            shutil.copytree(skill_src, destination)
            (destination / "evals" / "files").mkdir(parents=True)
            staged[key] = destination

        evals_dir = destination / "evals"
        files_dir = evals_dir / "files"
        shutil.copy2(fixture, files_dir / fixture.name)

        dataset_path = evals_dir / "evals.json"
        dataset = json.loads(dataset_path.read_text(encoding="utf-8")) if dataset_path.exists() else {
            "skill_name": skill,
            "evals": [],
        }
        dataset["evals"].append(
            {
                "id": task_id,
                "prompt": task["prompt"],
                "expected_output": task["expected_output"],
                "assertions": task["assertions"],
                "files": [f"files/{fixture.name}"],
            }
        )
        dataset_path.write_text(json.dumps(dataset, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")

    return list(staged.values())


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--repo-root", type=Path, default=REPO_ROOT)
    parser.add_argument(
        "--tasks",
        type=Path,
        default=None,
        help="fichier de tâches (défaut : <repo-root>/evals/tasks/golden-accounts.json)",
    )
    parser.add_argument("--staging", type=Path, required=True, help="répertoire de sortie, créé s'il manque")
    arguments = parser.parse_args()

    repo_root: Path = arguments.repo_root
    tasks_path = arguments.tasks or repo_root / "evals" / "tasks" / "golden-accounts.json"
    try:
        staged = build_datasets(repo_root, tasks_path, arguments.staging)
    except (OSError, ValueError, KeyError, json.JSONDecodeError) as error:
        print(f"::error::construction des jeux Tier 3 : {error}", file=sys.stderr)
        return 1

    for skill in staged:
        print(f"staged: {skill}")
    print(f"{len(staged)} jeu(x) de données Tier 3 construit(s) dans {arguments.staging}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
