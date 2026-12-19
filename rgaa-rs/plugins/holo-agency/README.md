# Holo Agency pour Claude Code

Installez le plugin depuis le marketplace du dépôt :

```text
/plugin install holo-agency --marketplace jamon8888/Holo-RGAA
```

Sa dépendance `rgaa-compte` installe le moteur partagé `rgaa-accessibility`. Configurez `RGAA_COMPTE_BASE_URL` et `RGAA_COMPTE_API_KEY` sur ce moteur pour accéder au portefeuille de l'agence. Lancez `/holo-agency:demarrer` ou demandez directement un brief, un audit ou une correction.

Les commandes `/holo-agency:rgesn` et `/holo-agency:seo-geo` guident les audits spécialisés. RGESN demande une capture réseau Holo. SEO/AEO/GEO demande un instantané figé. Le parcours RGAA complet utilise le skill `audit` de la dépendance.

Le plugin guide les rôles d'agence avec les outils existants. Il ne fournit pas encore de liaison vérifiée entre opportunités commerciales et bundles d'audit, ni de reprise automatique de conversation entre hôtes. Voir `docs/holo-agency/` pour le plan et `docs/mcpb.md` pour Claude Desktop.
