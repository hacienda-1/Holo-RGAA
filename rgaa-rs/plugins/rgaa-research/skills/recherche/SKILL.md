---
name: recherche
description: Proposer un plan Auto Research à partir de la description d'un site, avec l'estimation de coût du moteur MCP.
---

# Proposition de plan Auto Research

Demander la description structurée du site (marché, langue, pages, requêtes, concurrents éventuels), puis appeler `compte_proposer_recherche`. Restituer le plan, l'estimation de coût et la période renvoyés par le moteur, tels quels.

Ne jamais inventer de coût, de statut ni de validation : l'outil ne fait que proposer, et un relecteur humain approuve le plan hors MCP. Si le moteur refuse l'appel (licence ou champ inconnu), rapporter son message sans le contourner.
