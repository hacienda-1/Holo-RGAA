#!/usr/bin/env python3
"""Porte de publication du catalogue des plugins d'agences (issue #738, ADR 0006).

Publier un plugin d'agence, c'est ajouter son entrée à ``agency-plugins/catalogue.json``
par une PR. Ce script est la porte que la CI (``skill-checks.yml``) applique à cette PR :

- ``--paths`` vérifie le catalogue et les manifestes, puis imprime les racines de skills
  à passer au Tier 1 SkillEvaluator (une par ligne) ;
- ``--tier1 <rapports>`` refuse le catalogue tant qu'une skill d'un plugin catalogué n'est
  pas verte dans le ``summary.json`` produit par le workflow Tier 1 épinglé.

Sans dépendance tierce. Les tests sont dans ``scripts/tests/test_check_agency_catalogue.py``.
"""

from __future__ import annotations

import argparse
import json
import re
import sys
import tomllib
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[1]
CATALOGUE = Path("agency-plugins/catalogue.json")
ID_RE = re.compile(r"^[a-z0-9]+(-[a-z0-9]+)*$")
# Champs obligatoires de `SidecarManifest` (rgaa-analysis/src/sidecar.rs) : le contrat #417,
# relu en entier par le test Rust `agency_catalogue` ; ici seulement un premier filtre.
SIDECAR_REQUIRED = ("id", "version", "tests", "commande")


class CatalogueError(Exception):
    pass


def skill_dirs(plugin_dir: Path) -> list[Path]:
    skills = plugin_dir / "skills"
    if not skills.is_dir():
        return []
    return sorted(child for child in skills.iterdir() if (child / "SKILL.md").is_file())


def load_catalogue(repo: Path) -> list[dict]:
    """Entrées validées du catalogue ; lève CatalogueError à la première incohérence."""
    try:
        document = json.loads((repo / CATALOGUE).read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        raise CatalogueError(f"{CATALOGUE} illisible : {error}") from None
    if document.get("version") != 1 or not isinstance(document.get("plugins"), list):
        raise CatalogueError(f"{CATALOGUE} : attendu {{\"version\": 1, \"plugins\": [...]}}")
    seen: set[str] = set()
    for entry in document["plugins"]:
        if not isinstance(entry, dict) or set(entry) != {"id", "version", "chemin"}:
            raise CatalogueError(f"entrée invalide (clés id, version, chemin) : {entry!r}")
        plugin_id, version, chemin = entry["id"], entry["version"], entry["chemin"]
        if not isinstance(plugin_id, str) or not ID_RE.match(plugin_id) or plugin_id in seen:
            raise CatalogueError(f"id absent, mal formé ou en double : {plugin_id!r}")
        seen.add(plugin_id)
        if chemin != f"agency-plugins/{plugin_id}":
            raise CatalogueError(f"{plugin_id} : chemin attendu agency-plugins/{plugin_id}, reçu {chemin!r}")
        plugin_dir = repo / chemin
        try:
            manifest = json.loads((plugin_dir / ".claude-plugin" / "plugin.json").read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError) as error:
            raise CatalogueError(f"{plugin_id} : manifeste .claude-plugin/plugin.json illisible : {error}") from None
        if manifest.get("name") != plugin_id or manifest.get("version") != version:
            raise CatalogueError(
                f"{plugin_id} : le manifeste ({manifest.get('name')!r} {manifest.get('version')!r}) "
                f"ne correspond pas au catalogue ({plugin_id!r} {version!r})"
            )
        if not isinstance(manifest.get("author"), dict) or not manifest["author"].get("name"):
            raise CatalogueError(f"{plugin_id} : author.name (l'agence) manquant dans le manifeste")
        if not skill_dirs(plugin_dir):
            raise CatalogueError(f"{plugin_id} : aucune skill sous skills/*/SKILL.md")
        for sidecar in sorted((plugin_dir / "sidecars").glob("*/sidecar.toml")):
            try:
                declared = tomllib.loads(sidecar.read_text(encoding="utf-8"))
            except (OSError, tomllib.TOMLDecodeError) as error:
                raise CatalogueError(f"{sidecar.relative_to(repo)} illisible : {error}") from None
            missing = [key for key in SIDECAR_REQUIRED if not declared.get(key)]
            if missing or declared["id"] != sidecar.parent.name:
                raise CatalogueError(
                    f"{sidecar.relative_to(repo)} : champs manquants {missing} ou id différent du dossier"
                )
    return document["plugins"]


def normalise(path: str) -> str:
    path = path.removeprefix("/workspace/").removeprefix("./")
    return path.rstrip("/")


def tier1_refusals(repo: Path, entries: list[dict], reports: Path) -> list[str]:
    """Motifs de refus ; vide seulement si chaque skill cataloguée est verte au Tier 1."""
    if not entries:
        return []  # catalogue vide : rien à publier, la CI ne lance pas de Tier 1
    try:
        summary = json.loads((reports / "summary.json").read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        return [f"rapport Tier 1 absent ou illisible ({error}) : aucune publication sans Tier 1 vert"]
    if summary.get("error"):
        return [f"le Tier 1 n'a pas abouti : {summary['error']}"]
    rows = {normalise(row.get("path", "")): row for row in summary.get("skills") or [] if isinstance(row, dict)}
    refusals: list[str] = []
    for entry in entries:
        for skill in skill_dirs(repo / entry["chemin"]):
            key = skill.relative_to(repo).as_posix()
            row = rows.get(key)
            if row is None:
                refusals.append(f"{entry['id']} : {key} absent du rapport Tier 1")
            elif row.get("overall_status") != "passed" or row.get("exit_code") != 0 or row.get("error"):
                refusals.append(
                    f"{entry['id']} : {key} n'est pas vert au Tier 1 "
                    f"(statut {row.get('overall_status')!r}, code {row.get('exit_code')!r})"
                )
    return refusals


def main(argv: list[str] | None = None, repo: Path = REPO_ROOT) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--paths", action="store_true", help="valider le catalogue, imprimer les racines de skills")
    group.add_argument("--tier1", type=Path, metavar="RAPPORTS", help="dossier contenant summary.json du Tier 1")
    args = parser.parse_args(argv)
    try:
        entries = load_catalogue(repo)
    except CatalogueError as error:
        print(f"::error::catalogue d'agences refusé : {error}", file=sys.stderr)
        return 1
    if args.paths:
        for entry in entries:
            print(f"{entry['chemin']}/skills")
        return 0
    refusals = tier1_refusals(repo, entries, args.tier1)
    for refusal in refusals:
        print(f"::error::publication refusée : {refusal}", file=sys.stderr)
    if refusals:
        return 1
    print(f"catalogue d'agences publiable : {len(entries)} plugin(s), Tier 1 vert")
    return 0


if __name__ == "__main__":
    sys.exit(main())
