# PRD-01 : contrat Mistral et GLM 5.3 (région, conservation, réutilisation)

Consulté le 2026-11-24. Sources primaires Mistral AI uniquement (docs, aide, CGU/DPA). Aucune donnée projet envoyée.
Les extraits ont été lus via un outil de lecture de pages (résumé par modèle) : à revérifier sur la page avant de citer littéralement dans un contrat.

## Faits sourcés

> Cette section reflète la lecture initiale du 24/11/2026. Pour les faits revérifiés et les contradictions résolues depuis cette date, l’addendum du 11/12/2026 ci-dessous prévaut.

### Modèles
- Mistral Large 4 : id `mistral-large-4`, GA, v26.10, 5 nov. 2026. Aucune région ni politique de données sur la page. https://docs.mistral.ai/models/mistral-large-4
- Z.ai GLM 5.3 : « third-party open weight text model from Z.ai, hosted by Mistral », « served without Mistral modifications ». Endpoint `zai-glm-5-3`, GA, 15 sept. 2026, licence MIT, 1M contexte. Aucune région, aucune politique de données, aucun ZDR mentionné sur la page. https://docs.mistral.ai/models/zai-glm-5-3
- GLM 5.2 déprécié (9/29/2026), remplacé par GLM 5.3. https://docs.mistral.ai/models/zai-glm-5-2

### Région d'hébergement
- Défaut : « By default, your data is hosted in the European Economic Area (EEA) ». Endpoint US explicite = traitement aux États-Unis. Des données peuvent être « temporarily transferred outside of the European Union » selon la fonctionnalité ; les sous-traitants hors UE sont listés dans le Trust Center ; les clients Enterprise peuvent désactiver ces fonctions. https://help.mistral.ai/en/articles/347629-where-do-you-store-my-data-or-my-organization-s-data
- Inférence régionale : `api.mistral.ai` (global, défaut, pas de région garantie), `api.eu.mistral.ai` (« multiple data centers in EU and EFTA countries », x1.1 du tarif), `api.us.mistral.ai`. « Regional endpoints only serve models hosted in that region » ; « Available models vary by region » (vérifier via `models.list` sur l'URL régionale). Plan de contrôle (clés, facturation, analytics) non régional. Indisponibles en régional : Agents, Batch, Files API ; seul le function calling est supporté comme outil. https://docs.mistral.ai/inference/regional-inference
- La page régionale ne cite ni GLM ni aucun modèle tiers.

### Conservation
- Sans ZDR : durée non indiquée sur les pages fetchées (DPA : « duration of the Agreement » ; suppression sous 30 jours après la fin de l'accès, DPA §10.1). https://legal.mistral.ai/terms/data-processing-addendum
- « 30 jours glissants » d'abuse monitoring : mentionné uniquement via un résumé de recherche de la politique de confidentialité ; NON vérifié en lecture directe (la page privacy a été tronquée). https://legal.mistral.ai/terms/privacy-policy/
- DPA §2.3 : le monitoring d'abus s'applique aux API « except ... when zero data retention has been activated ».

### Zéro conservation (ZDR)
- Disponible en pay-as-you-go, appels API sans état uniquement, sur demande motivée, approbation discrétionnaire de Mistral. Exclus : Agents, Batch, Conversations, Libraries, /v1/files, Vibe Work, Chat, traces Studio. S'applique « across models, except Labs and Public Preview models ». Distinct de l'opt-out entraînement. https://docs.mistral.ai/admin/monitor-comply/zero-data-retention ; https://help.mistral.ai/en/articles/347612-can-i-activate-zero-data-retention-zdr

### Réutilisation pour l'entraînement
- CGU commerciales §4.2 : pas d'entraînement sur Customer Data/Outputs sauf exceptions listées (produits opt-in, Feedback, Order Forms, modèles Labs/Preview, §4.3). https://legal.mistral.ai/terms/commercial-terms-of-service
- DPA §2.3 : Mistral (responsable de traitement) peut entraîner « unless Customer is or has opted-out of training » ; le feedback (pouces) est réutilisé indépendamment de l'opt-out. Tension apparente avec CGU §4.2 : AMBIGU, à clarifier (ordre de priorité des documents, opt-out requis ou non par défaut sur l'API payante). https://legal.mistral.ai/terms/data-processing-addendum

### Sous-traitants
- DPA : liste renvoyée à https://trust.mistral.ai/subprocessors ; droit d'opposition 10 jours (§7.2). La page Trust Center est sans contenu accessible sans demande d'accès : LISTE INTROUVABLE publiquement.
- Transferts : pays à décision d'adéquation, sinon garanties/CCT (DPA §8). Art. 46 RGPD cité par l'aide.

## Les deux modèles sont-ils couverts de la même façon ?
- Aucune page officielle ne distingue GLM 5.3 de Mistral Large 4 pour région, rétention ou entraînement : les CGU/DPA sont génériques « Mistral AI Products ». GLM est « hosted by Mistral », donc relève a priori du même cadre, mais la garantie n'est PAS écrite modèle par modèle. INTROUVABLE : confirmation explicite que GLM 5.3 est servi dans l'UE via `api.eu.mistral.ai`. Seule source tierce (Requesty, non primaire, écartée) l'affirme.

## Non trouvé / à demander à Mistral
1. GLM 5.3 disponible sur `api.eu.mistral.ai` ? (appeler `models.list` sur l'endpoint EU avec une clé réelle).
2. Durée exacte de rétention sans ZDR (30 j ?) en source primaire.
3. Liste des sous-traitants (accès Trust Center).
4. Réconciliation DPA §2.3 / CGU §4.2 sur l'entraînement.
5. Politique de confidentialité et partner-served terms : ne mentionnent ni GLM ni Z.ai.

## Addendum — vérification des sources officielles (2026-12-11)

Contrôle en lecture directe des sources Mistral ci-dessous, sans envoyer de donnée projet. Ce relevé précise les faits au-dessus ; il ne prend aucune décision produit ou contractuelle.

### Établi par les sources consultées

- **GLM 5.3** est un modèle tiers de Z.ai hébergé par Mistral, identifiant `zai-glm-5-3`, licence MIT, contexte 1M. La note de disponibilité Mistral le déclare GA le **28 septembre 2026** ; cette source ne confirme pas la date du 15 septembre inscrite plus haut. [Fiche modèle](https://docs.mistral.ai/models/zai-glm-5-3) · [annonce GA](https://docs.mistral.ai/resources/release-notes/2026-09-28-zai-glm-5-3-general-availability)
- **Région** : Mistral indique que les données sont hébergées par défaut dans l’UE et que l’endpoint US explicite les héberge aux États-Unis. Les transferts temporaires hors UE dépendent des fonctionnalités utilisées. Pour l’inférence régionale, `api.mistral.ai` ne garantit pas de localisation ; `api.eu.mistral.ai` traite l’inférence dans des centres en UE et pays EFTA. Le plan de contrôle n’est pas régional. [Aide — stockage](https://help.mistral.ai/en/articles/347629-where-do-you-store-my-data-or-my-organization-s-data) · [Documentation — régionalisation](https://docs.mistral.ai/inference/regional-inference)
- **Rétention API hors ZDR** : la politique de confidentialité indique, pour son propre champ d’application, que sauf API spécifiques, les entrées et sorties API sont conservées le temps de générer la sortie puis **30 jours glissants** pour la surveillance des abus, sauf activation de ZDR. Cette politique précise toutefois qu’elle ne s’applique pas aux données personnelles traitées dans le cadre d’activités professionnelles ; pour ce cas commercial, le DPA autorise le monitoring d’abus sauf ZDR mais ne fixe pas cette durée. La durée commerciale exacte reste donc à confirmer contractuellement. [Politique de confidentialité, §§1 et 5](https://legal.mistral.ai/terms/privacy-policy/) · [DPA, §2.3](https://legal.mistral.ai/terms/data-processing-addendum/)
- **ZDR** : disponible sur demande, pour les organisations éligibles en pay-as-you-go et les endpoints stateless pris en charge. La doc cite notamment `/v1/chat/completions`, dit que ZDR s’applique aux modèles sauf Labs et Public Preview, et exclut Agents, Batch, Conversations, Libraries, Files API, Chat, Vibe Work et traces Studio Observability. La doc dit que Mistral peut approuver ou refuser la demande. GLM 5.3 est annoncé GA, mais aucune garantie ZDR propre à cet identifiant n’est publiée : la couverture dépend de l’endpoint effectivement appelé et de l’activation du compte. [Règles ZDR](https://docs.mistral.ai/admin/monitor-comply/zero-data-retention) · [fiche GLM 5.3](https://docs.mistral.ai/models/zai-glm-5-3)
- **Sous-traitants** : contrairement à l’observation précédente, la page Trust Center `/subprocessors` affiche actuellement une liste publique avec fournisseurs, pays et produits concernés (notamment Mistral Compute, CoreWeave, Microsoft et Google). Le DPA prévoit une liste tenue à jour et un délai d’objection de 10 jours après notification. La liste est évolutive ; conserver une copie datée pour une analyse contractuelle. [Trust Center — sous-traitants](https://trust.mistral.ai/subprocessors) · [DPA, §7](https://legal.mistral.ai/terms/data-processing-addendum/)
- **Entraînement** : les CGU commerciales disent que les données client et sorties ne sont pas utilisées pour l’entraînement sauf selon les paramètres par défaut du produit (opt-in ou opt-out), feedback, Order Form, ou modèles Labs/Preview. Le DPA autorise l’usage comme responsable de traitement sauf opt-out et précise que le feedback et l’input/output associés peuvent quand même servir. Le DPA prévaut en cas de conflit selon son §11.2 ; le réglage par défaut applicable au compte et à l’API reste à confirmer dans l’Order Form / paramètres du compte. [CGU commerciales, §§4.2–4.3](https://legal.mistral.ai/terms/commercial-terms-of-service/) · [DPA, §§2.3 et 11.2](https://legal.mistral.ai/terms/data-processing-addendum/)

### Non établi / à confirmer

1. **GLM 5.3 sur l’endpoint UE** : aucune page modèle consultée ne l’associe à une région. La doc officielle exige de vérifier la disponibilité régionale avec `models.list` sur la base URL régionale ; ce contrôle nécessite une clé Mistral et n’a pas été exécuté. La fiche globale et la disponibilité GA ne prouvent donc pas l’accès à `api.eu.mistral.ai`. [Régionalisation — disponibilité et `models.list`](https://docs.mistral.ai/inference/regional-inference)
2. **ZDR spécifique à GLM** : la règle officielle est générique, mais la liste des endpoints/modèles effectivement activés pour une organisation précise n’est pas publiquement vérifiable ici. Faire confirmer l’identifiant et le endpoint avec Mistral avant de traiter cela comme une garantie contractuelle. [Règles ZDR](https://docs.mistral.ai/admin/monitor-comply/zero-data-retention)
3. **Portée des transferts** : l’endpoint régional borne le traitement d’inférence décrit par cette documentation, pas l’ensemble du plan de contrôle ni nécessairement chaque fonctionnalité appelée. Vérifier la configuration exacte et les sous-traitants attachés aux fonctionnalités retenues. [Régionalisation](https://docs.mistral.ai/inference/regional-inference) · [Aide — stockage](https://help.mistral.ai/en/articles/347629-where-do-you-store-my-data-or-my-organization-s-data)
