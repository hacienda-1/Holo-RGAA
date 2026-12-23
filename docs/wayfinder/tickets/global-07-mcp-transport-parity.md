# GLOBAL-07 — Parité MCP stdio/HTTP et schémas

Labels : `wayfinder:task`, `priority:P1`

## Problème

Le router stdio et le dispatch HTTP ne partagent pas automatiquement le même catalogue. Un outil peut être ajouté sur un transport sans être disponible ou identique sur l’autre.

## Critères d’acceptation

- catalogue canonique identique après filtrage de profil ;
- mêmes schémas d’entrée/sortie et codes d’erreur ;
- tests exhaustifs tools/list et tools/call sur stdio et HTTP ;
- auth, licence et scopes vérifiés sur les deux transports ;
- pagination ou filtrage de profil déterministe ;
- aucune divergence silencieuse documentée comme support.

## Dépendances

#1034, #1036, #1045.

