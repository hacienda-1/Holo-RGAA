# IMPL-EAA-07 — Versionner les leviers EAA et l'opportunité de compte

- **Type** : implementation
- **Statut** : open
- **GitHub** : [#819](https://github.com/hacienda-1/Holo-RGAA/issues/819)
- **Dépendances** : IMPL-EAA-02; l’activation commerciale attend une revue humaine datée du levier
- **Spécification** : [implémentation EAA](../eaa-ecommerce-implementation.md)

## Travail

Compléter `rgaa-leviers` avec les textes EAA utiles au profil, sources, dates d'effet et de revue humaine. Mettre à jour `rgaa-opportunites` pour distinguer l'opportunité de mise en conformité EAA du levier existant relatif aux traceurs. Aucun texte juridique ne vient d'un agent.

## Acceptation

- Chaque levier actif a source officielle, validité et date de revue; une entrée périmée ne déclenche pas d'opportunité.
- Seuil d'exemption, transitions, charge disproportionnée et notification ne sont activés qu'après approbation juridique.
- L'opportunité ne prédit ni le montant ni une conformité et exige la revue humaine prévue par R13.

## Avancement

- `usable_levers` écarte les entrées sans revue, avec une revue future ou dont la revue date de plus de 365 jours. Les 365 jours forment une politique opérationnelle de fraîcheur, pas une durée juridique. Les sources du registre n’ont reçu aucune date de revue inventée par cette implémentation.
- Le registre référence maintenant séparément la directive EAA, l’article L. 412-13 du code de la consommation et l’article 47 de la loi n° 2005-102. Ces entrées n’ont pas de revue datée et ne peuvent donc déclencher aucune opportunité.
- La règle qui reliait l’EAA au contrôle RGPD des traceurs et à l’offre de mesure du consentement a été retirée : elle ne décrivait pas une opportunité EAA.
- Il n’y a pas encore de déclencheur EAA actif. Il sera ajouté après revue datée du levier et validation de son rattachement métier; les travaux du profil et du dossier technique continuent indépendamment.
