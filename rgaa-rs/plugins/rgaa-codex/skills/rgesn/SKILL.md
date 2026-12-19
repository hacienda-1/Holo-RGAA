---
name: rgesn
description: Évaluer une capture réseau Holo selon le RGESN, puis relier les mesures au code et aux vérifications.
---

# RGESN dans Codex

Demande une capture réseau JSON réelle et l'actif correspondant. Appelle `a11y.rgesn_audit` avec `capture_json` et les seuils ou déclarations disponibles. Présente les mesures, les exigences à revoir et les sections non évaluées. Le référentiel compte 78 critères, mais le moteur n'en mesure qu'un sous-ensemble et ne produit aucun score global.

Pour une correction demandée, recherche le composant concerné, inspecte ses appelants et tests, puis vérifie avec une nouvelle capture après accord. Les déclarations d'équipe et confirmations humaines ne se déduisent pas du code.
