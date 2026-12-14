# Plan B si les barrières pilote échouent

- Label: `wayfinder:grilling` (HITL)
- Status: resolved · Assignee: (unclaimed)
- Blocks: Financement · PRD unique
- Blocked by: (none — frontier)

## Question

Si moins de 3 pilotes sur 5 signent à 490 €/mois ou si le re-audit ne baisse pas de 50 %, vers quoi se replie-t-on, avec quel budget et quelle équipe ? Le repli v3 (secteur public et sur site) est lent.

## Context

Le v3 B.12 propose le repli public/sur site, ou une variante à 4 ETP en B.10. Appeler `grilling` et `domain-modeling`.

Vérification du modèle recalé : `research/prd-07-modele-v31.py` calcule le central, prudent, ambitieux et le stress « agences seules »; il ne calcule ni un portefeuille public/sur site après échec du pilote, ni une équipe de 4 ETP. Le stress agences seules (besoin de 1,903 M€) n'est donc pas un scénario de repli public. Les tableaux antérieurs §3 (Q14 appliquée : 1,154 M€; agences seules : 1,765 M€) proviennent du modèle v3 historique et ne sont pas directement comparables au modèle v3.1. Il manque un scénario de repli chiffré avec ses revenus, délais de vente, effectifs et coûts avant de comparer financement/équipe.

La porte pilote est double : moins de 3 contrats payants sur 5 à 490 €/mois **ou** une baisse du temps de ré-audit inférieure à 50 %. Le modèle ne simule pas ces issues. La sensibilité du segment sur site et l'absence d'un scénario 4 ETP soutenable conduisent à retenir une pause de trésorerie de 90 jours, pas un nouveau segment de croissance; le ticket #11 doit ajouter les obligations réelles avant de fixer le financement.

### Sensibilité exploratoire du segment « sur site (public, ESN) »

Exécution locale du modèle v3.1 en gardant ses hypothèses de prix/revenus et le segment `Sur site (public, ESN)` à 1/4/9 clients fin d'année, avec les autres segments à zéro : chiffre d'affaires 18/108/250 k€ (2027–2029). Le point bas atteint −2,682 M€ avec l'effectif central; avec la variante `PRUDENT_FTE` existante (3,5/5/8 ETP hors fondateurs, plus 2 fondateurs, soit **5,5/7/10 ETP au total**), il atteint −2,134 M€. Ce calcul n'est pas le plan B B.12 : il ne distingue pas les clients publics des ESN, n'intègre pas d'échec de pilote ni de nouveaux délais de vente, et conserve les tarifs/volumes historiques du modèle. Il montre toutefois que le segment sur site seul, avec ces hypothèses, ne peut pas être présenté comme un repli peu coûteux. Script et hypothèses : [`prd-07-modele-v31.py`](../research/prd-07-modele-v31.py) et [`modele_projection_v3.py`](../research/modele_projection_v3.py).

## Résolution — pause contrôlée, pas de pivot public/sur site

Si l'un des deux gates échoue, ne pas engager le scénario public/sur site ni le recrutement à 4 ETP. Arrêter l'acquisition et les recrutements prévus au central, garder une équipe transitoire de **2 fondateurs seulement** pendant **90 jours**, sans calibration ni nouveaux domaines, pour examiner si les clients déjà accessibles paient pour le périmètre existant. Aucun support ou service d'audit n'est vendu sans contrat couvrant son coût et, le cas échéant, un expert qualifié. Aucune vente ni déclaration de qualité ne s'appuie sur l'IA sans les gates de revue M1 et le protocole #06.

### Réserve de 90 jours

Dans le modèle v3, les deux fondateurs coûtent 205 k€/an chargés (95 k€ direction/commercial + 110 k€ technique). En conservant les coûts G&A et infrastructure de base du modèle par année, les dépenses fixes à 2 fondateurs sont 274 k€ en 2027, 313 k€ en 2028 et 371 k€ en 2029, soit une réserve de **68,5 à 92,75 k€ pour 90 jours** avant tout revenu. Le plafond de planification retenu est **93 k€**, calculé comme (205 + 130 + 36) / 4; il n'inclut ni dettes/engagements préexistants, ni impôts de fermeture, ni indemnités, ni support contractuel, ni coût d'un expert externe. Références des postes : HYP roles, G&A et infrastructure dans [`modele_projection_v3.py`](../research/modele_projection_v3.py). Ce montant est une réserve opérationnelle calculée sur les hypothèses du modèle, pas une prévision ni un financement obtenu.

Au terme des 90 jours, si aucune commande payante ne finance une offre révisée **ou** si la baisse du temps de ré-audit est inférieure à 50 %, arrêter les dépenses produit et soumettre la poursuite ou l'arrêt de l'activité aux associés. Ne pas réactiver le scénario de croissance avant preuve commerciale, coût mesuré et nouvelle projection.

Ce choix protège la trésorerie, mais ne prétend pas fournir un budget complet de fermeture. Le budget de financement #11 doit prévoir cette réserve et ajouter les engagements réels de l'entreprise avant toute décision.

Résolution enregistrée dans la Wayfinder principale : pause de 90 jours avec 2 fondateurs et réserve modélisée maximale de 93 k€; pivot public/sur site et variante 4 ETP écartés faute de scénario v3.1 soutenable et vérifiable.
