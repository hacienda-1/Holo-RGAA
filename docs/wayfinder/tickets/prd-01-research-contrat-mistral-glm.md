# Contrat Mistral et GLM 5.3 : région, conservation, réutilisation des données

- Label: `wayfinder:research` (AFK)
- Status: closed · Assignee: research agent
- Blocks: Souveraineté et message « IA en Europe » · Financement
- Blocked by: (none — frontier)

## Question

Que garantissent réellement les conditions publiques de l'API Mistral pour Mistral Large 4 et pour GLM 5.3 (modèle Z.ai servi par Mistral) : région d'hébergement, durée de conservation des requêtes, non-réutilisation pour l'entraînement, option zéro conservation, sous-traitants ? Les données de pages clientes sont-elles couvertes de la même façon pour les deux modèles ?

## Context

Q4 du PRD v3 est ouverte alors que B.1 affirme déjà « IA hébergée en Europe ». Sources primaires uniquement (docs et CGU officielles). Ne mettre aucune donnée du projet dans les requêtes. Écrire les faits dans `research/prd-01-contrat-mistral-glm.md`, chaque fait avec sa source.

## Answer (to record on resolution)

Resolution comment + context pointer in the map's Decisions-so-far.

## Resolution (closed; facts updated 2026-12-11)

- Faits revérifiés directement sur les sources Mistral : `research/prd-01-contrat-mistral-glm.md`, addendum 2026-12-11.
- `api.eu.mistral.ai` borne la région du traitement d'inférence documenté pour les modèles disponibles à cet endpoint. Le plan de contrôle et certaines fonctions/flux ne sont pas régionalisés; `api.mistral.ai` ne garantit pas une région. Vérifier la disponibilité du modèle avec `models.list` sur l'endpoint UE.
- GLM 5.3 est présenté comme modèle tiers Z.ai hébergé par Mistral, mais sa disponibilité sur l'endpoint UE et sa couverture ZDR ne sont pas confirmées publiquement. Même pour Large 4, ne déduire la disponibilité régionale de la seule fiche modèle.
- ZDR est soumis à demande/approbation et aux endpoints/fonctions compatibles. En contexte commercial, le DPA autorise le monitoring d'abus mais ne fixe pas sa durée; confirmer la rétention exacte dans les conditions du compte/Order Form.
- La page Trust Center rend désormais la liste des sous-traitants publique (dont Microsoft et Google). Les transferts et sous-traitants dépendent des fonctionnalités utilisées; conserver une copie datée pour l'analyse contractuelle.
- Les CGU commerciales et le DPA diffèrent sur les réglages d'entraînement par défaut; le DPA prévaut selon son §11.2, mais le réglage du compte/API doit être vérifié.
- Conséquence : aucune promesse globale « IA hébergée en Europe » ou « sans dépendance US ». La portée régionale documentée est UE + AELE (EU + EFTA), pas nécessairement limitée aux États membres de l'UE. Ne revendiquer une résidence dans un pays précis qu'après garantie contractuelle couvrant ce pays; vérifier aussi l'identifiant modèle, l'endpoint, les fonctions et flux activés et les conditions commerciales applicables.
