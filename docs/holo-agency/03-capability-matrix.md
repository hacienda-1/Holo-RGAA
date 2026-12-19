# Matrice des capacités

| Capacité | État | Référence |
|---|---|---|
| Audit RGAA assisté, périmètre complet 106 critères et correction guidée | Existant avec revue humaine et limites de couverture | `audit_url`, `analyze`, `rgaa-consultant`, `rgaa-codex` |
| Comptes, actifs, briefs et tableau de bord | Existant | `rgaa-compte` |
| Audit RGESN depuis une capture fournie | Existant, sous-ensemble mesuré sur le référentiel de 78 critères | `rgaa-mcp/src/tools/rgesn.rs`, ADR 0008 |
| SEO, AEO, GEO et schema | Existant, instantané à assembler | `rgaa-seo`, `seo.evaluate`, guide SEO |
| Parcours agence Claude Code et Codex | Premier incrément | `holo-agency`, skill Codex `agency` |
| Extension Claude Desktop du moteur | Existant, vérification par plateforme requise | `docs/mcpb.md` |
| Lien vérifié opportunité et bundle d'audit | Partiel | `rgaa-compte/README.md`, #622 |
| Handoff automatique entre hôtes | Proposé | Identifiants persistants et API |
| Dossier blanc complet et monitoring agence | Proposé | À vérifier et compléter |
| E-commerce DGCCRF et provenance IA | Découverte | Analyse des painpoints |

Les plugins de domaines existants couvrent aussi performance, traceurs, sécurité passive, obsolescence, délivrabilité et lisibilité pour moteurs IA. Vérifier l'outil et sa licence avant de l'offrir dans un parcours.

La [comparaison des domaines et des extensions](12-audit-domains-and-adjacencies.md) détaille les sorties vérifiables et classe les ajouts les moins coûteux.
