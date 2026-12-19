---
name: audit-rgesn
description: Évaluer l'écoconception RGESN depuis une capture réseau Holo et préparer les points à revoir par une personne.
---

# Audit RGESN assisté

1. Demande l'actif, la date et la capture réseau JSON produite par le moteur Holo. Si la capture manque, indique qu'un passage réseau est nécessaire. Ne fabrique pas une capture à partir d'une capture d'écran ou d'un rapport RGAA.
2. Appelle `a11y.rgesn_audit` avec `capture_json`. Fournis les seuils TOML ou la déclaration YAML uniquement s'ils existent. La déclaration propose des verdicts, et leur confirmation exige la clé de signature du relecteur.
3. Présente les mesures et statuts par exigence, les critères encore à revoir ou non évalués, la date, l'actif et les limites de collecte. Oriente les questions de stratégie, d'hébergement et d'organisation vers l'équipe responsable.
4. Si une correction est demandée, relie l'exigence aux ressources observées, propose le changement et compare une nouvelle capture après accord.

Le référentiel couvre 78 critères, mais le moteur ne mesure qu'un sous-ensemble. Aucun score RGESN global ni déclaration automatique de conformité. Le contexte réglementaire et les limites sont fixés dans `docs/adr/0008-statut-et-perimetre-du-rgesn.md`.
