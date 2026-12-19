---
name: audit-seo-geo
description: Évaluer SEO, AEO, GEO et données structurées depuis un instantané Holo avec sa couverture de données.
---

# Audit SEO, AEO et GEO

1. Demande l'URL, la date et l'instantané figé. Seuls `date` et `site` sont obligatoires dans le format du moteur. Les pages, robots, sitemaps et données Google doivent venir de collectes réelles ou d'exports autorisés. Voir `rgaa-rs/docs/seo/README.md` et `rgaa-rs/docs/seo/instantane.md`.
2. Utilise `seo.list_controls` pour connaître le catalogue et `seo.evaluate` avec `snapshot` pour le rapport. Filtre par `familles` si l'utilisateur demande SEO technique, `aeo`, `geo` ou `schema`.
3. Présente les écarts avec la nature du contrôle, les éléments observés et les sections absentes. `non_evalue` signifie donnée manquante. Le moteur n'émet aucun score global et un repère GEO n'est pas une conformité réglementaire.
4. `seo.evaluate` est libre. Si l'agence a la fonctionnalité de licence `Seo` et une clé Google configurée, `seo.collect_performance` peut compléter PSI et CrUX sur une URL publique. Explique les données indisponibles avant de recommander un correctif.

Ne présente pas comme mesurées les positions, citations de moteurs IA, backlinks ou requêtes Search Console si leurs sources ne figurent pas dans l'instantané.
