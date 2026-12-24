# Spécification d'implémentation — Annalysa EAA, profil e-commerce

- **Statut** : draft technique initialement basé sur la PRD v1.3; la carte Wayfinder #822 référence désormais la PRD v1.4 hors dépôt, dont la réconciliation avec cette spécification reste à faire. Validation juridique incomplète.
- **Source produit** : [PRD EAA secteur privé](../../.orca/drops/PRD-holo-eaa-secteur-prive.md) (fichier local ignoré par Git).
- **Carte de décision** : [Wayfinder EAA](../wayfinder/map-prd-eaa-secteur-prive.md).
- **Mise à jour** : 2026-12-10.

## 1. Portée

Construire le premier dossier EAA pour un **service de commerce électronique consommateur**, du parcours web/mobile à l'information et au support. Le produit documente des mesures, preuves, limites et décisions de revue; il ne certifie pas un opérateur et ne décide pas juridiquement de son exemption.

Le socle partagé `F-REF-1`/C-2 et le lancement du pilote M1 restent des prérequis de feuille de route. Les parcours authentifiés en production restent sous mandat et dépendent du pilote M1/D9; les profils, mesures synthétiques et dossiers techniques sans conclusion juridique peuvent être développés et vérifiés indépendamment. EPUB, applications natives, banque, transport, télécommunications et médias audiovisuels ne sont pas dans le premier profil.

## 2. Contrat de données

### Référentiel

Chaque exigence EAA est une donnée versionnée avec : identifiant qualifié `eaa:E-…`, type de service, citation légale et version, référence technique et version utilisées, **statut juridique de cette référence**, couverture par tests RGAA et/ou contrôles métier, méthode, preuves attendues et limites.

Le mapping doit être total pour un profil livré : chaque exigence est couverte par des clauses techniques versionnées et des contrôles pertinents, classée explicitement hors périmètre moteur avec justification, ou signalée comme mapping incomplet. Une citation générale à EN 301 549 et une méthode de revue ne suffisent pas à établir ce crosswalk. Un mapping absent/incomplet bloque l'agrégation complète et l'export. Une clause EN 301 549 peut servir de référence technique versionnée; elle ne vaut pas par elle-même présomption EAA.

### Deux axes distincts

- **Applicabilité du service** : `Applicable`, `Exempté`, `Hors champ`, `À établir`. Les faits et pièces qui fondent l'état sont conservés; le moteur ne déduit pas une exemption du site, de sa taille ou du crawl.
- **Résultat technique par exigence applicable** : `finding_observed`, `no_finding_on_mapped_controls`, `review_required` ou `outside_engine`. `not_applicable` est réservé aux exigences dont l'applicabilité a été explicitement revue comme exemptée ou hors champ. Seul un classement explicite du référentiel autorise `outside_engine`. Une preuve manquante, une étape non exécutée ou une revue attendue reste `review_required`.

L'agrégation est déterministe, sans LLM. `finding_observed` décrit un défaut relevé par un contrôle; `no_finding_on_mapped_controls` décrit uniquement l'absence de défaut observé dans les contrôles mappés. Aucun de ces résultats n'est traduit en conformité ou non-conformité juridique. Une exception juridique ne change pas le résultat technique; elle reste une décision documentée distincte.

## 3. Flux et responsabilités

1. Le profil sélectionne les exigences du service e-commerce et ses parcours/documentation attendus.
2. Le moteur collecte preuves publiques et mesures existantes; parcours authentifiés uniquement sous mandat et sur le poste de l'agence.
3. Les résultats et contrôles sont agrégés par exigence; aucune décision de revue n'est écrite par un agent.
4. Le gate EAA vérifie l'applicabilité documentée, la complétude des mappings, les preuves, les décisions attendues, les éléments d'information annexe V et la consignation des formes écrite et orale de l'information publique avec leur accessibilité déclarée (D. 412-57, 2°).
5. Le dossier affiche méthode, date, limites, sources/version du référentiel et résultat par exigence. Il n'affiche aucune certification ni présomption par défaut. La présence d'une description d'accessibilité ne vaut pas vérification de l'accessibilité réelle du contenu.

Les PDF publics liés depuis les pages échantillonnées sont téléchargés passivement et analysés localement. Aucune page connectée, soumission de formulaire ou API externe n'est utilisée sans mandat; les octets des documents ne quittent pas l'instance/poste autorisé.

Pour la remise interne par compte, le ZIP validé peut être stocké et téléchargé via l'API authentifiée sous `(org_id, compte_id)`. Cette API exige une valeur opérateur positive `RGAA_EAA_DOSSIER_RETENTION_DAYS`; sans elle, la création est désactivée. Les archives expirées ne sont plus lisibles. La durée effective vaut au moins 1826 jours (5 ans, conservation de la documentation technique) : une valeur plus basse est relevée à ce plancher avec un avertissement au démarrage. La suppression relève uniquement de la purge de rétention quotidienne (`purge_retention`), qui garde les dossiers EAA 5 ans au minimum.

## 4. Garde juridique

- D. 412-57 prévoit correction, notification des autorités et coopération en cas de non-conformité. Le logiciel ne dépose rien automatiquement. L'aide à préparer une notification (rappel, export de preuves ou brouillon) est **non spécifiée** jusqu'à résolution Wayfinder EAA-04 / Q-E8.
- Au 10/12/2026, la recherche n'a identifié aucune référence EN 301 549 publiée au JOUE au titre de l'EAA ni aucun acte d'exécution de la Commission adoptant une spécification technique EAA.
- D. 412-59 français prévoit une présomption pour les spécifications techniques sans répéter dans son alinéa la condition JOUE. La relation avec l'article 15 de la directive et l'application éventuelle à EN 301 549 attendent l'avis juridique Wayfinder EAA-03 / Q-E1. Aucun ticket ne peut activer ni afficher une présomption avant cet avis et une référence juridique versionnée.
- Les formulations destinées aux clients, les exceptions, l'applicabilité des offres hybrides et les règles de conservation restent soumises au juriste.

## 5. Frontières de code et tickets

| Domaine existant | Responsabilité cible | Ticket local | GitHub |
|---|---|---|---|
| `rgaa-core` (`qualified_id.rs`, `citations.rs`, bundle) | Propager les identifiants EAA sans casser `rgaa:`/`rgesn:` | [IMPL-EAA-01](tickets/eaa-impl-01-referential-ids.md) | [#813](https://github.com/hacienda-1/Holo-RGAA/issues/813) |
| `rgaa-core/data` | Référentiel versionné et profil e-commerce avec validation CI | [IMPL-EAA-02](tickets/eaa-impl-02-catalogue.md) | [#814](https://github.com/hacienda-1/Holo-RGAA/issues/814) |
| `rgaa-orchestrator` | Applicabilité et agrégation déterministe | [IMPL-EAA-03](tickets/eaa-impl-03-aggregation.md) | [#815](https://github.com/hacienda-1/Holo-RGAA/issues/815) |
| `rgaa-obscura`, `rgaa-core` | Parcours et preuves du profil e-commerce sous mandat | [IMPL-EAA-04](tickets/eaa-impl-04-parcours.md) | [#816](https://github.com/hacienda-1/Holo-RGAA/issues/816) |
| `rgaa-report` | Dossier et gate EAA, réutilisation limitée de `guard.rs` | [IMPL-EAA-05](tickets/eaa-impl-05-dossier.md) | [#817](https://github.com/hacienda-1/Holo-RGAA/issues/817) |
| `rgaa-test-corpus`, cassette | Compte doré, contre-exemples et rejeu déterministe | [IMPL-EAA-06](tickets/eaa-impl-06-corpus.md) | [#818](https://github.com/hacienda-1/Holo-RGAA/issues/818) |
| `rgaa-leviers`, `rgaa-opportunites` | Leviers datés/revus et règle d'opportunité après validation légale | [IMPL-EAA-07](tickets/eaa-impl-07-leviers.md) | [#819](https://github.com/hacienda-1/Holo-RGAA/issues/819) |
| `rgaa-mcp`, `rgaa-license` | Groupe d'outils et `Feature::EaaDossier` après E0 | [IMPL-EAA-08](tickets/eaa-impl-08-distribution.md) | [#820](https://github.com/hacienda-1/Holo-RGAA/issues/820) |
| À préciser après Q-E8 | Assistance de notification, sans dépôt automatique | [IMPL-EAA-09](tickets/eaa-impl-09-notification.md) | [#821](https://github.com/hacienda-1/Holo-RGAA/issues/821) |

## 6. Ordre et portes

```text
F-REF-1 / C-2 ──> IMPL-EAA-01 ──> IMPL-EAA-02 ──> IMPL-EAA-03 ──> IMPL-EAA-05 ──> IMPL-EAA-06
M1 + D9 ───────────────────────────────────> IMPL-EAA-04 ──┘
Avis juriste [Wayfinder EAA-03 / Q-E1](https://github.com/hacienda-1/Holo-RGAA/issues/811) ──> toute conclusion juridique future, activation d'une présomption ou opportunité commerciale EAA
IMPL-EAA-06 + prd-10 ─────────────────────────────────────> IMPL-EAA-08
Avis juriste + [Wayfinder EAA-04](https://github.com/hacienda-1/Holo-RGAA/issues/812) ─────> IMPL-EAA-09
```

Les tickets IMPL-EAA-01 à IMPL-EAA-06 composent le socle technique E0/E1 et ne dépendent pas d'un avis juridique pour les mesures descriptives, les tests ou l'export technique explicitement non évaluatif. IMPL-EAA-07 garde son levier inactif jusqu'à une revue humaine datée; sa règle incorrecte de rattachement aux traceurs est supprimée. IMPL-EAA-08 reste E2 et attend le merge des PR de groupe MCP/licence (#772) et les dépendances du corpus (#777) avant raccordement sans conflit. IMPL-EAA-09 reste hors périmètre comme décidé dans Wayfinder EAA-04.

## 7. Sortie de la première tranche

- Le service et les exigences sont versionnés et traçables jusqu'aux preuves.
- Une couverture partielle, un mapping incomplet, une mesure absente ou une revue attendue reste à revoir; aucun résultat technique n'est traduit en verdict de conformité.
- Les états d'applicabilité et de mesure sont indépendants et reproductibles.
- Le gate produit le dossier e-commerce uniquement si ses champs et preuves requis sont présents; les réserves juridiques sont visibles.
- Aucun libellé de certification, aucune présomption non autorisée et aucun dépôt automatique auprès d'une autorité.
