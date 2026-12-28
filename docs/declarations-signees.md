# Déclarations RGAA signées (#1058)

Seule la déclaration RGAA est signable. RGESN attend le contrat de provenance
(#1043) ; EAA reste un dossier à conclusion proposée, non opposable (#811).
SEO/AEO et campagne ne produisent que des rapports (décision 31).

## Habilitation

L'administrateur de l'organisation attribue le rôle par compte dans
`RGAA_ACCORDS_CLIENTS`, à l'identifiant du compte de revue (`RGAA_REVIEWERS`) :

```json
[{"identite": "<uuid du relecteur>", "compte_id": "<uuid du compte>", "role": "signataire_rgaa"}]
```

Sans répertoire, la signature est refusée. `administration` ne signe pas.
Attention : configurer ce répertoire active aussi le contrôle par compte sur les
clés d'API (voir `rgaa-core/src/autorisation.rs`).

## Routes (session de revue uniquement, ni clé d'API ni MCP)

| Route | Effet |
|---|---|
| `POST /review/declarations` sans `hash_approuve` | aperçu : `hash` et `html` |
| `POST /review/declarations` avec `hash_approuve` | publie ; 409 si le dossier a changé |
| `GET /review/declarations/{id}` | document et `etat` : `valide`, `invalidee`, `revoquee`, `expiree` |
| `POST /review/declarations/{id}/revocation` | révoque, `motif` obligatoire |

Corps : `audit_id`, `service`, `technologies`, `pack` (l'`ExportPack` : pages,
contact, dérogations, contenus non soumis), `schema_pluriannuel_url`,
`plan_action_url`.

## Conditions de publication

Audit complet ; aucune page en erreur ; chaque critère évalué et vérifié sur
chaque page ; tout critère non déterministe décidé par une personne ; chaque
non-conformité avec intitulé, preuve et recommandation ; compte client avec
mandat ; chaque URL auditée sur un actif du compte.

La validité est de 3 ans. Toute écriture qui change l'audit l'invalide
définitivement (trigger de la migration 025).
