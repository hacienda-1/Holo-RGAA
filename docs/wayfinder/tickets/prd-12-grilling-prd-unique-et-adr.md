# Structure du PRD unique et liste des ADR

- Label: `wayfinder:grilling` (HITL)
- Status: resolved · Assignee: (unclaimed)
- Blocks: (none — terminal decision)
- Blocked by: (none — dispositions recorded below)

## Question

Quelle est la structure finale du PRD unique (fichiers, numérotation Q unifiée, dating par commit) et quels ADR faut-il écrire (offre de tête, crédits D3, signature des ReviewEvent, pilote lint statique, juge Claude) ? Cette décision ferme la carte et fixe l'entrée de `to-spec` et `to-tickets`.

## Context

Terminal. Appeler `grilling` et `domain-modeling`.

- L'inventaire ADR au 2026-12-11 contient `0001`–`0006`, `0008` et `0009`. Aucun ne tranche la frontière de confiance de la revue humaine; `0010` est créé par cette résolution. Les prix, la sémantique D3, le pilote lint statique et l'option Claude restent dans les PRD : décisions produit révisables, sans ADR supplémentaire.
- Les décisions existantes ne doivent pas être dupliquées automatiquement en ADR : ne retenir que celles difficiles à inverser, surprenantes sans contexte et issues d'un vrai arbitrage.
- Clarifier les termes : le segment de marché prioritaire du Wayfinder (agences/ESN e-commerce) peut différer de la cohorte pilote du PRD Europe (cabinets d'audit), choisie pour juger la qualité. Voir `GLOSSARY.md`.
- La source historique PRD v3.1 mentionne Q1–Q14, mais aucun registre complet de ces questions n'existe dans les fichiers actuels; `rg` ne trouve que des références ponctuelles. Ne pas reconstruire des questions manquantes. La source de vérité est le PRD plateforme et ses identifiants U/Q-U, plus les tickets de la carte.
- Les sujets pays, RGAA 5, Ara, licence/gouvernance, Chrome et vente directe sont traités ci-dessous avec portée, déclencheur et propriétaire; ils ne sont pas des exigences de M1.
- Contrôle de complétude : #05–#11 disposent maintenant d'une résolution produit ou d'une condition de preuve explicite; les résultats empiriques de #06 et les engagements financiers réels restent des gates d'exécution, pas des faits déclarés acquis.

### Inventaire ADR retenu

- **ADR 0010 — décision de revue humaine hors du chemin agent**, créée : décision difficile à inverser, frontière de sécurité non évidente, et arbitrage entre signature serveur pratique et authentification humaine hors bande. Son statut accepté décrit la décision produit; #572/#573 restent des portes d'implémentation ouvertes.
- **Pas d'ADR crédits** : D3 et #10 fixent le plafond dur et la complétion partielle avec tests non exécutés en `review/budget`; la sémantique est documentée dans le PRD Europe et le ticket #10.
- **Pas d'ADR business** : segments, prix, pilote lint, et option Claude restent dans les PRD. D6 est déjà tranchée; les montants restent des hypothèses jusqu'aux preuves #06.
- La numérotation démarre à `0010` après le plus haut numéro existant `0009`; ne pas réutiliser le trou `0007` sans retrouver son historique.

## Résolution

Le PRD plateforme v2.9, encore au statut de brouillon, est le document chapeau courant; le PRD Europe v3.7 et le PRD Holo Compte v2.3 en sont les annexes détaillées. Le PRD plateforme v2.6 est un brouillon historique non normatif; le PRD v3.1 de recalage devient une source historique, sans registre Q1–Q14 inventé. Les dispositions différées et leurs déclencheurs sont inscrits dans la carte principale; le cadrage de la Wayfinder est clos, tandis que les gates d'exécution #572/#573, les mesures #06, les engagements financiers et les validations externes restent ouverts.
