# Comment valider les hypothèses maîtresses avant de fixer les prix

- Label: `wayfinder:grilling` (HITL)
- Status: resolved · Assignee: (unclaimed)
- Blocks: Scénario de référence · Offre et prix finaux
- Blocked by: (none — frontier)

## Question

Quelles preuves faut-il avoir, avant quel jalon, pour l'hypothèse de revente à 150–250 € par site, le coût de CI ≤ 62 € par site et par an, et la qualité de Mistral face à Claude ? Quels seuils d'arrêt, et qui mesure ?

## Context

Aucune des trois n'est mesurée. B.14 les liste comme hypothèses mais B.4 présente la revente comme une preuve. Appeler `grilling` et `domain-modeling`.

État vérifié au 2026-12-11 : le coût CI de 62 €/site/an est une entrée du scénario, pas une mesure livrée ; la revente à 150–250 €/site/mois n'a pas de validation client documentée ; le protocole de calibration existant couvre d'autres modèles/familles et ne mesure pas Mistral contre Claude. L'étude agences/ESN (`docs/strategy/etude-existant-offres-agences-esn.md`, §6.3–7) appelle elle-même ses prix des hypothèses et décrit les entretiens et le MVP concierge comme des travaux à faire, pas comme des résultats déjà collectés. Le PRD pilote fixe déjà deux barrières à mesurer : 3 contrats payants sur 5 à 490 €/mois et −50 % de temps de ré-audit. Aucune de ces valeurs ne valide à elle seule les trois hypothèses.

**Décalage de périmètre à traiter dans #10 :** le PRD v3.1 pose 150–250 €/site/mois pour la revente, tandis que l'étude agences/ESN propose environ 50–150 €/mois pour l'abonnement agence, auquel s'ajoute une veille revendue par site sans montant. Ce ne sont pas les mêmes unités ni la même composante de prix. L'étude prévoit 10 entretiens (5 agences, 5 ESN) puis un MVP concierge sur 3 portefeuilles (environ 30 sites); elle ne rapporte pas encore ces résultats. La validation distingue donc abonnement agence, prix de revente/site et coûts de service et exige des engagements payants plutôt que des intentions déclarées.

**Portée des mesures :** le seuil de 62 €/site/an est comparé au coût variable mesuré sur un workload explicite; la mesure partielle de 0,13 $/page en `low` n'est pas comparable sans hypothèses de volume, taux de ré-audit et coûts inclus. La calibration existante (familles d'indices RGAA, un sous-ensemble déjà mesuré) ne constitue pas un benchmark comparatif Mistral/Claude; le jeu commun, la référence humaine et la règle de décision sont fixés ci-dessous.

Le modèle source applique bien 62 €/site/an comme COGS direct (`coût_site × 62 / 12`, [calcul](../research/modele_projection_v3.py)); il ne décrit pas dans cette formule une part de support ou de frais généraux. La mesure pilote doit reproduire cette définition, puis afficher séparément les coûts exclus.

Lecture détaillée du script : les 62 € sont une hypothèse unitaire non sourcée, réutilisée pour 22,75 sites moyens par agence et 40 sites directs. Le COGS total du modèle ajoute séparément infrastructure de base, frais de paiement, commissions partenaires et coût de mise en service; les salaires de support sont dans la masse salariale/opex, sans allocation par site. Le test doit donc publier deux chiffres distincts : coût variable/site/an comparable aux 62 € (avec workload et postes inclus explicités) et coût complet/service/site/an incluant support et infrastructure allouée. Seul le premier valide l'entrée du modèle; le second détermine la marge réellement vendable.

## Protocole retenu

| Hypothèse | Preuve et échéance retenues | Responsable | Règle de décision |
|---|---|---|---|
| Revente par site | Avant d'approuver une grille : compléter les 10 entretiens et le concierge sur 3 portefeuilles/≈30 sites prévus par l'étude; facturer séparément abonnement agence, prix/site et coûts de service. Le gate général de 3 contrats sur 5 à 490 €/mois valide l'intérêt du pilote, pas le tarif/site. | Produit + commercial | Une hypothèse de prix/site n'est retenue que si au moins 3 des 5 pilotes signent une commande payante qui affiche explicitement cette unité et ce prix; une intention ou un devis ne compte pas. Sinon, garder le prix en hypothèse et revoir l'unité. |
| Coût CI ≤62 €/site/an | Avant toute promesse de marge ou généralisation de D5 : reproduire la ligne variable/site du modèle sur le workload mesuré du pilote, publier le volume, les postes inclus et la méthode d'annualisation; publier séparément le coût complet/site avec support et infrastructure allouée. | Ingénierie + finance | Conserver l'entrée de 62 € seulement si le coût variable mesuré annualisé ne la dépasse pas; au-delà, recalculer le modèle et la grille. La marge se décide sur le coût complet, pas sur le seul coût variable. |
| Qualité Mistral vs Claude | Avant toute comparaison commerciale : benchmark aveugle apparié sur les mêmes preuves/tâches, référence humaine test-retest d'au moins 80 % d'accord avant toute comparaison (sinon, rejeter la référence), au moins 36 cartes et deux étiqueteurs; rapporter faux « pertinent », faux « non pertinent » et désaccord humain. Aucun résultat IA ne devient un verdict de conformité sans décision humaine signée. | Expert accessibilité + relecteur indépendant | Garder Mistral par défaut seulement si son taux de faux « pertinent » reste ≤10 % des éléments rejetés par l'humain, son taux de faux « non pertinent » ≤25 % des éléments acceptés par l'humain (plafonds indicatifs du protocole de calibration), et son taux de faux « pertinent » n'est pas supérieur à Claude sur le jeu commun. Sinon, conserver Claude comme option et Mistral avec revue renforcée, sans bascule automatique. |

Le ticket est résolu comme **protocole de validation**, pas comme preuve que les hypothèses sont déjà vraies : aucun résultat de vente, coût pilote ou benchmark Mistral/Claude n'est disponible. Les montants restent des hypothèses jusqu'aux seuils ci-dessus; le ticket #10 ne peut les qualifier de prix approuvés avant ces mesures.

## Résolution

Les trois hypothèses sont maintenues en statut « à tester » avec seuils d'arrêt explicites. Les propriétaires sont des rôles, pas des personnes nommées; l'équipe les désignera à l'exécution. Le seuil général 3/5 à 490 €/mois n'est pas une preuve du prix de revente/site.
