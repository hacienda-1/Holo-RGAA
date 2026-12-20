#!/usr/bin/env python3
"""Garde de couverture SkillEvaluator pour les skills Holo Agency (issue #1005).

Vérifie, sans clé de fournisseur ni installation Python tiercée :

1. chaque répertoire ``rgaa-rs/plugins/*/skills`` du dépôt est répertorié dans
   le workflow ``.github/workflows/skill-checks.yml`` (contrôle Tier 1) et dans
   le catalogue ``evals/catalog/plugins.toml`` (périmètre Tier 2) — un plugin
   ajouté doit être pris en charge le jour où il atterrit ;
2. toute entrée de ces deux listes qui pointe vers un répertoire de skills
   existe vraiment sur le disque ;
3. chaque référence à ``NVIDIA/SkillEvaluator`` dans ``.github/workflows/``
   utilise le SHA épinglé et chaque image ``ghcr.io/nvidia/skillevaluator*``
   le digest épinglé (ADR 0006 : l'outil est « Experimental », une montée de
   version se relit et se re-épingle à la main, ici et dans ce script).

Les auto-vérifications ci-dessous prouvent que les détections fonctionnent sur
des violations synthétiques, sans aucune donnée réelle dans ce script.
"""

from __future__ import annotations

import re
import sys
import tomllib
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[1]

# Réépinglage manuel après relecture (ADR 0006). Mettre à jour ces deux
# constantes dans le même commit que le workflow, jamais avant.
PINNED_WORKFLOW_SHA = "4ed3aecd24d368b74e9e9ea21fac08a104723667"
PINNED_IMAGE_DIGEST = (
    "sha256:8302f0d2674759782bc8f59ed78ce4a1ba3de1c4bd01e3c1c17025780f92d674"
)

PLUGIN_SKILLS_RE = re.compile(r"^rgaa-rs/plugins/[^/]+/skills$")


def discover_skill_roots(repo: Path) -> set[str]:
    """Racines ``rgaa-rs/plugins/*/skills`` contenant au moins une skill."""
    roots: set[str] = set()
    plugins_dir = repo / "rgaa-rs" / "plugins"
    if not plugins_dir.is_dir():
        return roots
    for plugin in sorted(plugins_dir.iterdir()):
        skills = plugin / "skills"
        if not skills.is_dir():
            continue
        if any(child.is_dir() and (child / "SKILL.md").is_file() for child in skills.iterdir()):
            roots.add(f"rgaa-rs/plugins/{plugin.name}/skills")
    return roots


def parse_paths_blocks(workflow_text: str) -> set[str]:
    """Entrées des blocs ``paths: |`` d'un workflow (scalar, pas la liste ``on:``)."""
    entries: set[str] = set()
    lines = workflow_text.splitlines()
    index = 0
    while index < len(lines):
        line = lines[index]
        if line.strip() == "paths: |":
            indent = len(line) - len(line.lstrip())
            index += 1
            while index < len(lines):
                following = lines[index]
                stripped = following.strip()
                if not stripped or stripped.startswith("#"):
                    index += 1
                    continue
                if len(following) - len(following.lstrip()) <= indent:
                    break
                entries.add(stripped)
                index += 1
            continue
        index += 1
    return entries


def load_catalog_plugins(repo: Path) -> set[str]:
    """Liste ``plugins`` de ``evals/catalog/plugins.toml``."""
    catalog = repo / "evals" / "catalog" / "plugins.toml"
    with catalog.open("rb") as handle:
        document = tomllib.load(handle)
    plugins = document.get("plugins")
    if not isinstance(plugins, list) or not all(isinstance(item, str) for item in plugins):
        raise ValueError(f"{catalog}: la clé « plugins » doit être une liste de chaînes")
    return set(plugins)


def check_coverage(
    roots: set[str],
    workflow_paths: set[str],
    catalog_plugins: set[str],
    repo: Path,
) -> list[str]:
    """Écarts de couverture et d'existence entre les trois listes."""
    problems: list[str] = []
    for root in sorted(roots - workflow_paths):
        problems.append(f"skill root absent du workflow skill-checks.yml (Tier 1) : {root}")
    for root in sorted(roots - catalog_plugins):
        problems.append(f"skill root absent du catalogue evals/catalog/plugins.toml (Tier 2) : {root}")
    for entry in sorted((workflow_paths | catalog_plugins)):
        if not PLUGIN_SKILLS_RE.match(entry):
            continue  # entrées non plugin (globs de docs, etc.) : hors périmètre
        if not (repo / entry).is_dir():
            problems.append(f"entrée répertoriée mais absente du disque : {entry}")
    return problems


def check_pinning(workflows: dict[str, str]) -> list[str]:
    """Chaque référence à l'évaluateur est-elle épinglée (SHA + digest) ?"""
    problems: list[str] = []
    for name, text in sorted(workflows.items()):
        for number, line in enumerate(text.splitlines(), start=1):
            code = line.split("#", 1)[0].rstrip()
            if "nvidia/skillevaluator/" in code.lower() and not code.endswith(f"@{PINNED_WORKFLOW_SHA}"):
                problems.append(
                    f"{name}:{number}: référence NVIDIA/SkillEvaluator sans le SHA épinglé "
                    f"@{PINNED_WORKFLOW_SHA}"
                )
            if "ghcr.io/nvidia/skillevaluator" in code.lower() and PINNED_IMAGE_DIGEST not in code:
                problems.append(
                    f"{name}:{number}: image ghcr.io/nvidia/skillevaluator sans le digest épinglé "
                    f"@{PINNED_IMAGE_DIGEST}"
                )
    return problems


def self_check() -> None:
    """Preuve que les détections mordent, sur des violations synthétiques."""
    synthetic_roots = {"rgaa-rs/plugins/nouveau-plugin/skills"}
    problems = check_coverage(synthetic_roots, set(), set(), Path("/nonexistent"))
    assert any("skill-checks.yml" in problem for problem in problems), problems
    assert any("plugins.toml" in problem for problem in problems), problems

    block = "jobs:\n  skills:\n    with:\n      paths: |\n        rgaa-rs/plugins/a/skills\n        # commentaire\n        rgaa-rs/plugins/b/skills\n      min-score: 70\n"
    assert parse_paths_blocks(block) == {
        "rgaa-rs/plugins/a/skills",
        "rgaa-rs/plugins/b/skills",
    }, parse_paths_blocks(block)
    # La liste de déclenchement `on: paths:` n'est pas un bloc scalaire : ignorée.
    assert parse_paths_blocks("on:\n  pull_request:\n    paths:\n      - \"evals/**\"\n") == set()

    pinning = check_pinning({"x.yml": "uses: NVIDIA/SkillEvaluator/.github/workflows/evaluate-skills.yml@deadbeef"})
    assert any("SHA épinglé" in problem for problem in pinning), pinning
    pinning = check_pinning({"x.yml": "image: ghcr.io/nvidia/skillevaluator-tier1@sha256:" + "0" * 64})
    assert any("digest épinglé" in problem for problem in pinning), pinning
    assert check_pinning(
        {
            "x.yml": (
                f"uses: NVIDIA/SkillEvaluator/.github/workflows/evaluate-skills.yml@{PINNED_WORKFLOW_SHA}\n"
                f"image: ghcr.io/nvidia/skillevaluator-tier1@{PINNED_IMAGE_DIGEST}"
            )
        }
    ) == []
    assert check_pinning({"x.yml": "uses: nvidia/skillevaluator/.github/workflows/evaluate-skills.yml@deadbeef"})
    assert check_pinning({"x.yml": f"uses: NVIDIA/SkillEvaluator/workflow.yml@deadbeef # @{PINNED_WORKFLOW_SHA}"})


def main() -> int:
    self_check()

    roots = discover_skill_roots(REPO_ROOT)
    if not roots:
        print("aucune racine de skills détectée sous rgaa-rs/plugins — incohérent avec le dépôt", file=sys.stderr)
        return 1

    workflow_paths: set[str] = set()
    workflows: dict[str, str] = {}
    for workflow in sorted((REPO_ROOT / ".github" / "workflows").glob("*.yml")):
        text = workflow.read_text(encoding="utf-8")
        workflows[str(workflow.relative_to(REPO_ROOT))] = text
        if workflow.name == "skill-checks.yml":
            workflow_paths = parse_paths_blocks(text)

    if not workflow_paths:
        print("skill-checks.yml : aucun bloc « paths: | » trouvé", file=sys.stderr)
        return 1

    problems = check_coverage(roots, workflow_paths, load_catalog_plugins(REPO_ROOT), REPO_ROOT)
    problems += check_pinning(workflows)

    if problems:
        for problem in problems:
            print(f"::error::couverture SkillEvaluator : {problem}", file=sys.stderr)
        return 1

    print(f"couverture SkillEvaluator OK : {len(roots)} racines de skills, pinning SHA+digest vérifié")
    return 0


if __name__ == "__main__":
    sys.exit(main())
