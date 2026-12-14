# IMPL-EAA-08 — Distribuer le groupe MCP EAA sous licence

- **Type** : implementation
- **Statut** : open
- **GitHub** : [#820](https://github.com/hacienda-1/Holo-RGAA/issues/820)
- **Bloqué par** : IMPL-EAA-06, arbitrage offre prd-10, voie E2
- **Spécification** : [implémentation EAA](../eaa-ecommerce-implementation.md)

## Travail

Ajouter les outils lecture/demande `eaa.*` au moteur MCP existant et `Feature::EaaDossier` à `rgaa-license`, selon les conventions actuelles de groupes et de tiers. Le plugin reste utilisable seul en audit ponctuel local; prix hors de ce ticket.

Le raccord attend la fusion des PR ouvertes qui modifient les mêmes surfaces : #772 (groupes/licence MCP) et #777 (corpus). Aucun fichier MCP, licence ou corpus touché par ces PR n’est modifié ici; l’intégration EAA sera faite sur leur état fusionné.

## Acceptation

- Groupe absent de la liste d'outils si la licence ne donne pas accès à `EaaDossier`.
- Les outils ne peuvent pas écrire directement un statut de conformité ou une approbation.
- Le profil e-commerce peut être audité sans compte client; aucune promesse de prise en charge des profils différés.
- Aucun tarif ou statut juridique n'est codé dans les skills.
