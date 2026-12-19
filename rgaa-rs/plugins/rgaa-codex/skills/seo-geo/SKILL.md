---
name: seo-geo
description: Évaluer un instantané Holo pour SEO, AEO, GEO et schema, puis relier les écarts mesurés au dépôt.
---

# SEO, AEO et GEO dans Codex

Demande l'instantané figé avec `date` et `site`, ainsi que les sections réellement collectées. Appelle `seo.list_controls` et `seo.evaluate` avec `snapshot`, en filtrant par `familles` selon la demande. Distingue les exigences, recommandations et repères. Une section absente rend `non_evalue`. Aucun score global n'est produit.

Pour les écarts reliés au code, recherche le composant commun, propose une correction minimale et vérifie un nouvel instantané après accord. `seo.evaluate` est libre. `seo.collect_performance` requiert la fonctionnalité de licence `Seo` et une clé Google configurée. Ne prétends pas mesurer des positions, backlinks ou citations IA sans leurs données source.
