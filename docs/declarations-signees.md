# Déclarations RGAA signées (#1058)

Les déclarations RGAA et RGESN sont signables. EAA reste un dossier à conclusion
proposée, non opposable (#811).
SEO/AEO et campagne ne produisent que des rapports (décision 31).

## Habilitation

L'administrateur de l'organisation attribue le rôle par compte dans
`RGAA_ACCORDS_CLIENTS`, à l'identifiant du compte de revue (`RGAA_REVIEWERS`) :

```json
[{"identite": "<uuid du relecteur>", "compte_id": "<uuid du compte>", "role": "signataire_rgaa"}]
```

Le rôle `signataire_rgesn` se donne de la même façon et ne signe que les
déclarations RGESN ; `signataire_rgaa` ne signe pas RGESN, et inversement.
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

## Déclaration RGESN

`POST /review/declarations/rgesn` (même circuit : aperçu sans `hash_approuve`,
publication avec, 409 si le dossier a changé). Corps : `audit_id`, `service`,
`hash_approuve`. La déclaration est rendue à partir des observations de domaine
`Rgesn` de l'audit enregistré : par page, les critères évalués avec leur état
(conforme, non conforme, non applicable), les critères non évalués listés à part,
et l'empreinte de la preuve. Aucun taux n'est calculé (ADR 0008).

Un critère `needs_review` ou `unknown`, une observation incomplète ou sans
empreinte valent « non évalué ». Un audit sans observation RGESN, ou sans aucun
critère évalué, est refusé (422) : pas de déclaration vide. Mêmes conditions
d'organisation et d'actifs que RGAA ; la lecture et la révocation passent par
les routes `/review/declarations/{id}` existantes. Validité : 3 ans.

## Référentiel, version, périmètre et observations d'autres domaines

Référentiel, version et périmètre sont obligatoires : sans référentiel ou sans
périmètre, la publication est refusée (422) ; la version est attribuée par compte
et par type. Les observations des autres domaines de l'audit (hors domaine déclaré
et hors contrôles SEO du rapport consultant) sont rattachées à la déclaration
(`observations` : domaine, URL, source, état, complétude, empreinte, sans détail).
Leur URL doit être sur un actif du compte, comme les pages. Elles n'entrent dans aucun taux : le score RGAA ne change jamais à cause d'un autre domaine.
