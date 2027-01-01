#!/usr/bin/env python3
"""Evaluate the evidence manifest for the 1,000-audit production soak gate."""

from __future__ import annotations

import argparse
import json
import math
from pathlib import Path
from typing import Any

TARGET_AUDITS = 1_000
TARGET_CONCURRENCY = 8


def finite_number(value: Any) -> bool:
    if type(value) not in (int, float):
        return False
    try:
        return math.isfinite(value)
    except OverflowError:
        return False


def evaluate(report: dict[str, Any]) -> tuple[str, list[str]]:
    if report.get("target_audits") != TARGET_AUDITS or report.get("concurrency") != TARGET_CONCURRENCY:
        return "non_evalue", ["la charge doit respecter les 1 000 audits et les 8 audits concurrents verrouillés par #37"]

    budget = report.get("budget")
    required = (
        "started",
        "settled",
        "audit_errors",
        "peak_concurrency",
        "cpu_count",
        "obscura_workers",
        "duration_seconds",
        "peak_rss_mib",
        "obscura_version",
    )
    if report.get("audit_errors") is not None:
        if type(report["audit_errors"]) is not int or report["audit_errors"] < 0:
            return "non_evalue", ["le compteur d’erreurs doit être un entier positif ou nul"]
        if report["audit_errors"] > 0:
            return "failed", [f"{report['audit_errors']} erreurs d’exécution"]
    missing = [key for key in required if report.get(key) is None]
    if missing:
        return "needs_review", [f"preuve ou décision manquante : {', '.join(missing)}"]

    counts = ("started", "settled", "audit_errors", "peak_concurrency", "cpu_count", "obscura_workers")
    if any(type(report[key]) is not int or report[key] < 0 for key in counts):
        return "non_evalue", ["les compteurs doivent être des entiers positifs ou nuls"]
    measurements = ("duration_seconds", "peak_rss_mib")
    if any(not finite_number(report[key]) or report[key] <= 0 for key in measurements):
        return "non_evalue", ["les mesures doivent être des nombres finis strictement positifs"]
    if report["obscura_version"] != "0.2.4":
        return "non_evalue", ["la version Obscura mesurée ne correspond pas au pin du dépôt (0.2.4)"]
    if report["cpu_count"] == 0 or report["obscura_workers"] == 0 or report["peak_concurrency"] == 0:
        return "non_evalue", ["CPU, workers et concurrence observée doivent être positifs"]
    if report["peak_concurrency"] != TARGET_CONCURRENCY or report["obscura_workers"] != max(report["cpu_count"], 2):
        return "non_evalue", ["la concurrence observée doit atteindre 8 et Obscura doit respecter son budget workers (1/CPU, minimum 2)"]
    if report["started"] != TARGET_AUDITS or report["settled"] != report["started"]:
        return "non_evalue", ["la preuve doit couvrir exactement 1 000 audits terminés"]
    if not isinstance(budget, dict):
        return "needs_review", ["budget manquant"]
    missing_budget = [key for key in ("max_duration_seconds", "max_peak_rss_mib", "decision_ref", "decided_by") if budget.get(key) is None]
    if missing_budget:
        return "needs_review", [f"budget ou décision manquant : {', '.join(missing_budget)}"]
    if any(
        not finite_number(budget[key]) or budget[key] <= 0
        for key in ("max_duration_seconds", "max_peak_rss_mib")
    ):
        return "non_evalue", ["les budgets approuvés doivent être des nombres finis strictement positifs"]
    if not all(isinstance(budget[key], str) and budget[key].strip() for key in ("decision_ref", "decided_by")):
        return "non_evalue", ["la référence de décision et son auteur doivent être renseignés"]

    failures = []
    if report["duration_seconds"] > budget["max_duration_seconds"]:
        failures.append("budget de durée dépassé")
    if report["peak_rss_mib"] > budget["max_peak_rss_mib"]:
        failures.append("budget mémoire dépassé")
    return ("failed", failures) if failures else ("passed", ["preuve complète dans les budgets approuvés"])


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("manifest", type=Path, help="JSON du rapport de soak")
    args = parser.parse_args(argv)
    try:
        report = json.loads(args.manifest.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        print(f"non_evalue: rapport illisible ({error})")
        return 3
    if not isinstance(report, dict):
        print("non_evalue: le rapport doit être un objet JSON")
        return 3

    status, reasons = evaluate(report)
    print(f"{status}: {'; '.join(reasons)}")
    return {"passed": 0, "failed": 1, "needs_review": 2, "non_evalue": 3}[status]


if __name__ == "__main__":
    raise SystemExit(main())
