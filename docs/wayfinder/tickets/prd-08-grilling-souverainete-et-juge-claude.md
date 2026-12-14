# Message souveraineté et juge Claude en option (Q12)

- Label: `wayfinder:grilling` (HITL)
- Status: closed · Assignee: claude (session courante)
- Blocks: PRD unique
- Blocked by: (none — frontier)

## Question

Que peut-on affirmer sur la souveraineté de l'IA, et accepte-t-on un juge Claude en option hors mode Souverain si Mistral reste sous le seuil de qualité ? Quelle formulation commerciale tient face aux faits du contrat ?

## Context

Dépend des faits sur GLM 5.3 servi par Mistral. Appeler `grilling` et `domain-modeling`.

Faits revérifiés sur sources officielles le 2026-12-11 (`research/prd-01-contrat-mistral-glm.md`) : l'endpoint régional UE garantit la région pour l'inférence documentée, pas pour tout le plan de contrôle ; la disponibilité UE et le ZDR de GLM 5.3 restent non établis publiquement ; la durée commerciale exacte de rétention reste contractuelle. Le message ne peut donc pas promettre une IA entièrement hébergée en Europe pour GLM avant `models.list` sur endpoint UE et validation des flux/fonctions employés. La décision Claude reste indépendante : Mistral par défaut ou Claude juge optionnel en mode Confort.

## Answer (to record on resolution)

Resolution comment + context pointer in the map's Decisions-so-far.

## Resolution (closed)

- Décision déjà portée par le PRD Europe v3.5, D6 : Mistral Large 4 juge par défaut en mode Confort; l'auditeur peut choisir Claude comme juge, sur son propre abonnement. Le choix Claude est accepté comme option produit; aucun seuil automatique de bascule Mistral→Claude n'a été décidé.
- Le mode Souverain se limite à `off`, BYOK ou modèle local et ne requiert aucun agent tiers. BYOK transmet néanmoins les données au fournisseur choisi; ne pas généraliser « sans dépendance US » à toutes ses configurations. Le mode Confort utilise les agents et modèles configurés et ne porte pas cette promesse.
- En conséquence, le PRD Europe v3.5 remplace « IA européenne incluse » et « sans dépendance US » non qualifié par des formulations limitées aux flux réellement utilisés; une promesse de localisation doit préciser modèle, endpoint et agent.
- Ne pas promettre une « IA entièrement hébergée en Europe » pour Mistral/GLM sur la seule base de l'endpoint régional : la portée UE de GLM 5.3 et les flux exacts restent à confirmer par `models.list`, vérification des fonctions utilisées et conditions contractuelles.
- Références : [PRD Holo-RGAA Europe, D6 et tableau des modes](../../strategy/PRD-holo-rgaa-europe.md); [recherche contractuelle Mistral/GLM](../research/prd-01-contrat-mistral-glm.md).
