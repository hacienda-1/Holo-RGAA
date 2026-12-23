# MCP-03 — Profils de capacités MCP

Labels : `wayfinder:task`, `area:mcp`, `priority:P1`

Parent : Wayfinder map — réduire et structurer la surface MCP

## Problème

Un client reçoit actuellement les audits, le SEO, l’EAA, les comptes, les connecteurs et les opérations de développement dans un même catalogue.

## Travail

Introduire des profils configurables sans dupliquer le moteur : `minimal`, `a11y`, `seo`, `account` et `developer`. Le profil sélectionne les outils visibles et ne remplace pas les contrôles d’autorisation ou de licence.

## Critères d’acceptation

- le profil minimal ne contient pas d’écriture de compte, de connecteur ni `explore` ;
- chaque profil expose une liste déterministe ;
- une tentative d’appel d’un outil absent du profil est refusée proprement ;
- les licences et scopes restent appliqués après filtrage ;
- la documentation indique le profil utilisé ;
- les tests couvrent au moins minimal, a11y et developer.

## Bloque

- MCP-02

