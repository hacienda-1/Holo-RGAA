# IMPL-EAA-04 — Mesurer les parcours e-commerce sous mandat

- **Type** : implementation
- **Statut** : open
- **GitHub** : [#816](https://github.com/hacienda-1/Holo-RGAA/issues/816)
- **Bloqué par** : IMPL-EAA-02, IMPL-EAA-03, lancement M1 et D9; parcours authentifiés sous mandat uniquement
- **Spécification** : [implémentation EAA](../eaa-ecommerce-implementation.md)

## Travail

Configurer le profil e-commerce avec les parcours pertinents (navigation vers produit, panier, identification, sécurité, signature/paiement quand présents) sur `rgaa-obscura/src/guided.rs` et les sondes existantes. Réutiliser les mesures existantes; verser chaque observation comme preuve liée à l'exigence.

## Avancement

- `rgaa-obscura::eaa_journeys` ajoute un plan de parcours configurable pour produit, panier et étapes optionnelles d’identification, sécurité, signature et paiement; chaque étape fournie est observée par arbre d’accessibilité et capture d’écran.
- Le plan e-commerce liste explicitement les étapes attendues et celles configurées; la recherche est maintenant une étape optionnelle. Une étape absente reste visible comme non configurée, pas comme non applicable.
- Les étapes d’identification, sécurité, signature et paiement imposent la garde du mandat écrit. Le plan n’effectue aucune saisie, signature, action d’achat ou soumission de commande; l’absence d’une URL d’étape ne vaut pas non-applicabilité.
- `rgaa-orchestrator::eaa_journey::execute_eaa_journey` exécute le plan par l’API de mandat, convertit les artefacts locaux en références SHA-256 et retourne une observation par ID mappé. Le signal axe-core `image-alt` est maintenant rattaché au contrôle assisté `EAA-C-III-C-INTERFACE-COVERAGE` et produit uniquement `FindingObserved` avec revue humaine; une absence de signal, une preuve illisible ou une étape manquante reste `RequiresReview`, jamais « Conforme ».
- `execute_eaa_service_dossier` combine plusieurs parcours dans un même dossier, fusionne les preuves des exigences communes et garde `RequiresReview` si l’un des parcours partagés est incomplet. La readiness de revue d’applicabilité reste distincte et non renseignée par le parcours.
- Vérification unitaire avec exécuteur simulé : garde de mandat sans appel d’exécuteur, preuves locales hachées, étapes checkout manquantes conservées à revoir, fusion de plusieurs parcours dans un dossier sans applicabilité inférée.
- À chaque observation de l'arbre AX, le parcours lance aussi axe-core dans la même session CDP et conserve son JSON comme preuve hachée facultative. Il collecte aussi les divergences candidates entre texte des labels visibles et `aria-label`, sans les classer comme défauts. Une panne d'une sonde est jointe aux notes sans interrompre le parcours; toute observation garde la revue humaine requise.
- Les commandes CDP et axe sont bornées à 30 secondes. Le test d'intégration navigateur lance Chromium sur les fixtures locales de support, produit et checkout; il vérifie l'empreinte de l'arbre, la détection axe du `image-alt` planté et le candidat `Email` / `Contact address`. Le checkout synthétique utilise un mandat de test explicite et ne soumet rien. Le test passe avec Chromium Playwright fourni par `CHROMIUM_BIN`; le binaire système `chromium` est un wrapper Snap incompatible avec le HOME de cet environnement. Il est activé par le workflow CI EAA et ignoré dans les suites standard.
- Vérification actualisée : la suite combinée de `rgaa-core` et `rgaa-orchestrator` passe (359 tests, dont le test qui lie un `image-alt` axe-core à III(c) sans verdict); le rejeu Chromium EAA réel des fixtures locales passe avec le binaire Playwright. Clippy `--all-targets -D warnings` sur ces deux crates et `cargo fmt --check` passent.
- Le ticket reste ouvert : l’intégration au rejeu cassette/compte doré, le parcours e-commerce complet M1/D9 et l'exécution d'un parcours authentifié réel restent à faire. Le mandat de test ne couvre que le checkout synthétique local; aucun compte marchand ni identifiant n'a été utilisé.

## Acceptation

- Le parcours incomplet ou une étape non exécutée reste `À revue`; il ne peut contribuer à un état `Conforme`.
- Aucun mécanisme d'authentification à deux étapes n'est présenté comme obligation générale.
- Parcours connecté exécuté seulement avec mandat, localement; aucun contenu authentifié envoyé à un service externe.
- Le compte doré démontre un défaut connu et son lien aux exigences pertinentes.
