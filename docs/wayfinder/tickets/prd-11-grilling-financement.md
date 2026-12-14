# Stratégie de financement

- Label: `wayfinder:grilling` (HITL)
- Status: resolved · Assignee: (unclaimed)
- Blocks: PRD unique
- Blocked by: (none — financing route decided; execution gated by evidence)

## Question

Levée d'amorçage, aides Bpifrance, prêts d'honneur ou variante sans levée à 4 ETP : quelle trajectoire retient-on et sur quel montant, vu le scénario de référence et le plan B ?

## Context

Le v3 historique annonce 0,8 à 1,1 M€. Le modèle de référence v3.1 (`research/prd-07-modele-v31.py`), exécuté le 2026-12-11, donne un point bas central de 1,138 M€ et un stress « agences seules » de 1,903 M€ ; le scénario prudent vaut 1,856 M€ et l'ambitieux 0,704 M€. Ces chiffres précèdent tout plan B approuvé et dépendent encore d'hypothèses commerciales non validées. Appeler `grilling` et `domain-modeling`.

## Dispositifs vérifiés (11/12/2026, sources institutionnelles)

- **Bourse French Tech** : subvention plafonnée à 30 k€, jusqu'à 50 % des dépenses éligibles (jusqu'à 70 % selon la catégorie), programme pouvant durer 24 mois; aucune dépense antérieure au dépôt n'est retenue. Même au plafond, cela ne représenterait qu'environ 2,6 % du besoin central de 1,138 M€; à traiter comme complément conditionnel, pas comme financement du scénario entier. [Bpifrance — Bourse French Tech](https://www.bpifrance.fr/catalogue-offres/bourse-french-tech)
- **Prêt d'honneur Initiative France** : prêt à la personne, 0 %, sans garantie, 3–50 k€, moyenne publiée de 10 k€ et attribution par comité local après examen du plan. Le plafond ne représente qu'environ 4,4 % du besoin central, et n'est ni automatique ni versé à la société. [Initiative France — prêt d'honneur](https://www.initiative-france.fr/nos-solutions/financement-le-pret-d-honneur.html/)
- **Aide au développement de l'innovation / Prêt Innovation R&D Bpifrance** : piste potentiellement plus dimensionnante, mais limitée aux dépenses et phases de R&D éligibles; Bpifrance décrit une modulation selon risque, entreprise et phase, et l'édition 2025 du dispositif Prêt Innovation R&D indiquait 50 k€–3 M€, dans la limite de 80 % des dépenses présentées, avec dépenses postérieures à l'accord. Ce montant ne doit pas être inscrit comme acquis avant qualification du programme, de l'entreprise et des dépenses avec la direction régionale. [Aide au développement de l'innovation](https://lelab.lab.cloud.bpifrance.fr/toutes-nos-solutions/aides-concours-et-labels/aides-a-l-innovation-projets-individuels/aide-pour-le-developpement-de-l-innovation) · [Bpifrance, édition 2025 des dispositifs (PDF)](https://www.bpifrance.fr/sites/default/files/2025-03/Plan%20Climat%202025%20-%20Pr%C3%A9sentation%20des%20dispositifs%20-%20mars%202025.pdf#page=66)
- **French Tech Seed** : à ne pas traiter comme une subvention générale; la source Bpifrance décrit un co-investissement d'amorçage deeptech avec structures labellisées/privé. L'adéquation d'un produit logiciel RGAA sans origine recherche établie n'est pas démontrée ici. [Bpifrance — présentation du plan Deep Tech](https://presse.bpifrance.fr/le-plan-deep-tech-opere-par-bpifrance-financera-davantage-de-start-ups-issues-des-laboratoires-de-recherche-et-developpera-des-innovations-a-forte-intensite-technologique/)

Conséquence : Bourse French Tech et prêt d'honneur sont des apports auxiliaires, pas une réponse autonome au besoin central. Le repli à 4 ETP est écarté par #09; une trajectoire sans levée dépendrait d'un prêt innovation réellement obtenu et adossé à des dépenses éligibles, ou d'un nouveau plan de coûts/revenus fondé sur des commandes payantes, qui n'est pas encore chiffré. Ne pas additionner ces dispositifs au plan central comme s'ils étaient confirmés.

Le plan B résolu en #09 prévoit une réserve opérationnelle de 68,5–92,75 k€ pour 90 jours avec deux fondateurs seulement; le plafond de planification est 93 k€. Ce scénario est une branche après échec pilote, **pas un supplément** au besoin central de 1,138 M€. Il exclut engagements/dettes existants, indemnités, impôts de fermeture et expertise sous-traitée; avant de fixer la levée ou le financement de repli, la direction doit ajouter ces obligations réelles et une estimation de charge des tâches M1.

## Résolution — levée d'amorçage conditionnelle

Retenir une levée d'amorçage comme **route de financement du scénario central**, avec une enveloppe de planification de **1,138 M€** issue du modèle v3.1. Ne pas déposer de demande ou annoncer ce montant comme besoin ferme avant : (1) les résultats de prix/coûts de #06; (2) le découpage et l'estimation des tâches M1 (#05); (3) l'ajout des engagements, dettes et frais réels absents du modèle. Les aides et prêts d'honneur admissibles sont des compléments non comptabilisés au scénario de base. Le prêt innovation n'entre dans la base qu'après qualification écrite de l'éligibilité et des dépenses par Bpifrance. Le French Tech Seed n'est pas retenu sans origine deeptech démontrée.

Si un gate pilote échoue avant la levée, appliquer #09 : pause de 90 jours, 2 fondateurs, réserve opérationnelle de planification plafonnée à 93 k€; ne pas poursuivre le plan central ni recruter 4 ETP. Cette réserve n'inclut pas les obligations de fermeture et doit être complétée par les comptes réels.

Cette résolution choisit une route de travail, pas une autorisation de lever, une offre de titres ou un engagement de financement; les chiffres du modèle restent conditionnels aux preuves et à la mise à jour financière.

## Note de la carte Holo Compte (2026-12-02)

Le PRD Holo Compte (`docs/strategy/PRD-holo-compte-agences-esn.md`, décision C-6) n'engage **aucun recrutement avant la porte de son jalon J0b**. Si cette porte est franchie, Holo Compte doit entrer dans le scénario de financement avec une capacité dédiée ; d'ici là, il ne consomme que le socle commun avec le pilote Europe (C-1, C-2). Voir `docs/wayfinder/map-holo-compte.md`.
