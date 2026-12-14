# Offre et grille tarifaire retenues

- Label: `wayfinder:grilling` (HITL)
- Status: resolved · Assignee: (unclaimed)
- Blocks: PRD unique
- Blocked by: Résultats des expériences prévues dans #06 (prix, coût variable, qualité comparative)

## Question

Quelles offres le PRD unique décrit-il, avec quels prix : Agence 10/25/50, Cabinet, Public/sur site, Consultant, Communauté ? Quelle part reste en hypothèse à tester ? Comment s'articulent les modes Souveraine et Confort du dépôt avec ces offres ?

## Context

Crédits : plafond dur D3, un audit commencé va toujours à son terme. Pilote : lint statique seul. Appeler `grilling` et `domain-modeling`.

Écarts factuels à arbitrer entre les PRD et le modèle :

- Le scénario financier [`modele_projection_v3.py`](../research/modele_projection_v3.py) utilise pour les agences un mix de 490/990/1 690 €/mois associé à 10/25/50 sites; les consultants sont modélisés à 29 €/mois + 3 audits à 49 €, les cabinets à 5 sièges à 59 € + 5 audits à 39 €, l'e-commerce direct à 1 490 €/mois pour environ 40 sites, et le sur-site à 30 k€/an.
- Le [PRD Holo Compte](../../strategy/PRD-holo-compte-agences-esn.md) (§0.4, §8.1, O-1 à O-9) fixe une autre unité : agence + comptes clients suivis, pas sites; 79–149 €/mois pour Agence et 3–5 €/compte suivi/mois au-delà du forfait sont explicitement des hypothèses à mesurer. Le prix ESN reste ouvert jusqu'à J2. Il n'autorise aucune des valeurs du modèle v3 comme prix approuvé.
- Le [PRD Europe](../../strategy/PRD-holo-rgaa-europe.md) vend des modes Souverain/Confort, avec crédits IA prépayés séparément et plafond dur; ce sont des modes d'exécution, pas une grille de segments qui tranche à elle seule le prix Agence/Consultant/Cabinet.
- La règle centrale du Wayfinder (« plafond dur, audit commencé mené à terme ») a besoin d'une définition de « mené à terme ». Le PRD Europe vérifie le solde avant chaque appel et laisse le test en `review` avec cause `budget` si le solde est épuisé : l'audit peut donc produire un résultat complet avec une partie des tests IA en revue, sans garantir chaque appel planifié. Décider si cette complétion avec revue satisfait la promesse, ou s'il faut réserver le coût maximal avant démarrage; ne pas promettre l'exécution de tous les appels sous un plafond strict sans mécanisme défini.

Le protocole #06 est résolu, mais aucun résultat d'expérience n'est disponible. Chaque valeur reste donc étiquetée comme prix approuvé, hypothèse de test ou simple entrée de modèle, avec son unité (site, compte suivi, siège, audit, palier) et son périmètre d'IA. Le ticket #05 fixe maintenant le périmètre M1 : revue humaine signée et lint statique seul dans la CI.

## Résolution — architecture retenue, prix toujours en hypothèses

- **Agence/ESN (segment prioritaire)** : retenir l'unité du PRD Holo Compte, agence + comptes clients suivis. La base de 79–149 €/mois et 3–5 €/compte suivi/mois reste une hypothèse jusqu'aux commandes observées selon le protocole #06. Ne pas mélanger avec le prix de revente par site.
- **Pilote M1** : 490 €/mois est un prix de test, pas un tarif public approuvé; le gate 3/5 mesure le pilote, tandis que le prix/site requiert une commande dont l'unité et le montant sont explicités.
- **Autres valeurs du modèle v3** : 490/990/1 690 € pour 10/25/50 sites, 29 € + audits pour consultants, sièges + audits pour cabinets, 1 490 €/mois en direct et 30 k€/an sur site restent des entrées de scénario, pas des tarifs validés. Les consultants, la vente directe, les cabinets et le secteur public ne reçoivent pas de grille commerciale finale avant données dédiées; les cabinets restent la cohorte pilote et non le segment prioritaire.
- **Modes** : Souverain et Confort sont des modes de déploiement/inférence; ils ne sont pas des segments ni des paliers de prix. Les crédits IA restent séparés des licences.
- **Complétion et crédits** : conserver le plafond dur sans réserver le coût maximal avant démarrage. Un audit déjà lancé se termine comme objet et rend ses preuves disponibles; tout test IA non exécuté faute de solde est marqué `review` avec cause `budget`. « Audit terminé » ne garantit donc pas que chaque appel IA prévu a été exécuté. Afficher cette couverture partielle dans le résultat et ne jamais fabriquer un verdict.

La grille publique reste différée jusqu'aux mesures de #06. La décision clôt le périmètre produit et la sémantique des crédits; elle ne transforme pas les tarifs d'essai ou de modèle en prix approuvés.
