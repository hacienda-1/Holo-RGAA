# GLOBAL-05 — Contrat batch : fan-out indépendant versus campagne site

Labels : `wayfinder:task`, `priority:P0`

## Problème

Le CLI `urls-file` construit un audit de site global. L’API batch réalise un fan-out d’audits indépendants et calcule une moyenne des URLs réussies. Le même vocabulaire peut donc produire une interprétation fausse.

## Critères d’acceptation

- l’API nomme explicitement le résultat `fan_out` tant qu’il n’y a pas d’agrégat site ;
- `execution_completed` et `assessment_complete` sont distincts ;
- failed/excluded/not-tested sont visibles dans le résultat ;
- la moyenne affiche son dénominateur et n’est jamais une déclaration de conformité ;
- une campagne site possède couverture, échantillon, critères transverses et gate ;
- CLI, API, MCP et rapports utilisent le même vocabulaire ;
- reprise et idempotence sont documentées.

## Tranche #1048

L’API expose `execution_mode: "fan_out"` à la création, au statut et aux
résultats. `taux_global_moyen_denominator` reprend le nombre d’URLs auditées
utilisé par la moyenne. Le CLI `analyze --urls-file` reste un audit site
agrégé. Ces deux formes ne sont pas interchangeables et `fan_out` ne constitue
pas une déclaration de conformité du site.

La séparation `execution_completed` / `assessment_complete`, les états
`excluded` / `not_tested`, le contrat complet d’échantillonnage et le gate de
campagne sont laissés à #1042; ils ne sont pas ajoutés par cette tranche.

## Dépendances

#33, #42, #91, #1038, #1042, #180, #500.

