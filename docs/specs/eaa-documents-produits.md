# Spécification d’implémentation — inventaire EAA des documents et produits TIC

- **Statut** : draft technique, à rattacher à [Wayfinder #1276](https://github.com/hacienda-1/Holo-RGAA/issues/1276)
- **Profil** : e-commerce consommateur; exigences EAA Annexe I III(a), III(b) et IV(g)(i)
- **Base code** : `rgaa-core`, `rgaa-obscura`, `rgaa-orchestrator::eaa_pdf`, `rgaa-report`, `rgaa-test-corpus`
- **Garde juridique** : avis et décisions d’applicabilité restent humains; cette tranche n’émet pas de conclusion EAA.

## 1. Problème constaté sur master

Le dépôt sait déjà télécharger et sonder localement un nombre borné de PDF publics découverts depuis des pages échantillonnées (`capture_and_probe_public_documents`). Le dossier peut conserver des observations PDF avec provenance, empreintes, erreurs d’inspection et limite de couverture. Le corpus EAA comprend aussi un JSON d’inventaire synthétique des produits utilisés pour fournir le service.

Il manque une interface typée commune reliant ces artefacts au profil et aux preuves : l’inventaire produit reste une fixture, l’observation documentaire vise surtout des PDF publics, et le rattachement à une obligation/ligne ZB/contrôle reste incomplet. Les formats non PDF, les documents fournis pendant des parcours, les documents privés sous mandat et les produits physiques/TIC non observables ne doivent pas disparaître du dossier ni être transformés en mesure réussie par défaut.

## 2. Contrat fonctionnel

Chaque artefact inventorié porte un identifiant stable, une catégorie, son propriétaire/source, son contexte d’usage, sa version ou date d’observation, ses relations aux exigences/contrôles et les références d’évidence disponibles. Les catégories minimales sont : page/webview, document numérique, logiciel ou service TIC, produit TIC utilisé pour fournir le service, information produit, et artefact inconnu.

Les états de traitement restent distincts : observé, inspecté, non accessible, non pris en charge, erreur d’inspection, hors périmètre moteur avec justification, et à revoir. L’absence de mesure, une erreur ou un format non pris en charge ne devient jamais `NoFindingObserved`. Une preuve est référencée par son identifiant haché existant; les octets restent dans `EvidenceStore`.

## 3. Architecture retenue

- `rgaa-core` garde le catalogue EAA et les identifiants de référence. Ne pas y placer les octets, chemins locaux ou détails de parseurs.
- `rgaa-obscura` continue de capturer les pages et preuves. Le collecteur PDF existant reste borné et observation-only.
- `rgaa-orchestrator` assemble inventaire, observations et preuves en contrôles/revues par exigence, sans inférer l’applicabilité ni appeler un LLM pour décider.
- `rgaa-report` conserve la structure des observations de dossier, rend provenance/limites et bloque l’export si une exigence applicable manque de preuve ou de revue.
- Les parseurs de formats sont des modules internes de collecte derrière une petite interface qui reçoit des octets déjà acquis et retourne des observations typées; le réseau et la résolution URL restent sous les gardes existantes de `rgaa-spider`.

On n’ajoute pas de trait de parseur extensible tant qu’un second adaptateur réel ne justifie pas cette seam. Pour la tranche initiale, le parseur PDF est réutilisé, puis les autres formats retournent `Unsupported`/`RequiresReview` jusqu’à leur tranche dédiée.

## 4. Tranches d’implémentation

- [IMPL-EAA-11 — inventaire typé](tickets/eaa-impl-11-inventaire-artefacts.md) · GitHub #1287
- [IMPL-EAA-12 — documents non-web](tickets/eaa-impl-12-documents-non-web.md) · GitHub #1288
- [IMPL-EAA-13 — produits TIC](tickets/eaa-impl-13-produits-tic.md) · GitHub #1289

### A. Inventaire typé et traçabilité

Remplacer l’inventaire fixture-only par des types sérialisables/versionnés et une validation déterministe : identifiants uniques, type connu, source non vide, référence de preuve valide, mapping vers exigence existante et pas de liens inconnus. L’inventaire ne constitue pas une déclaration d’applicabilité ou de conformité du produit.

**Acceptation** : données de fixture parsées avec le même modèle que le runtime; chaque item a un état et une provenance; doublon, lien inconnu ou champ requis vide est rejeté; ancienne observation JSON conserve ses valeurs par défaut compatibles.

### B. Documents non-web

Raccorder l’observation PDF actuelle aux lignes EAA concernées et inventorier les autres formats numériques découverts dans le service (au minimum PDF, HTML téléchargé/embarqué, images de documents; formats additionnels explicitement listés comme non pris en charge). Ne pas télécharger un contenu privé ou suivre une URL sans passer par les gardes réseau existantes. La sonde observe structure, métadonnées, texte et signaux utiles; toute interprétation normative demeure une revue humaine.

**Acceptation** : fixture PDF balisé, non balisé et scanné; résultats distincts (observations disponibles vs probe échouée); limites de taille/compte/temps; type non pris en charge reste visible et à revoir; preuve source/document/probe hachée et archivable; aucune issue ne peut être “no finding” à partir d’une simple capture.

### C. Produits TIC utilisés pour fournir le service

Transformer l’inventaire synthétique en collecte opérateur par service : catégorie, fournisseur, modèle/version, rôle dans le parcours, fonctions concernées, source de l’information, responsable et pièces disponibles. Relier ces éléments à III(a), puis exposer les questions de revue nécessaires aux exigences produit applicables; le système ne déduit pas les Sections I/II ni l’exemption du produit.

**Acceptation** : inventaire vide ou partiel bloque la complétude de III(a) et explique ce qui manque; item déclaré hors moteur requiert justification et évidence; changement de version produit invalide/requiert la revue liée; l’export inclut les pièces des observations hors moteur.

## 5. Contrat d’évidence et sécurité

- Réutiliser `EvidenceStore` et `sha256:<digest>:<artifact_id>`; le dossier archive résout et revalide chaque preuve.
- Appliquer les limites existantes ou les définir avant d’élargir les téléchargements : nombre d’artefacts, octets totaux par run, temps de sonde et nombre d’observations.
- Traiter nom/type MIME/extension comme indices, pas comme preuve du format; inspecter le contenu localement et échouer de façon fermée.
- Les documents authentifiés ou issus d’un compte opérateur exigent un mandat; pas de soumission, upload, transaction ni envoi vers un fournisseur distant.
- Les détails sensibles (chemins, cookies, contenu privé) ne sont pas journalisés. Le dossier expose une référence hachée et une limite de collecte, pas un chemin local.

## 6. Vérification

- Tests unitaires de parsing/validation des inventaires, mapping, format et transitions d’état.
- Fixtures déterministes pour PDF balisé, PDF image/scanné, PDF invalide, type non pris en charge, produit inconnu, preuve manquante et preuve altérée.
- Test de bout en bout assemble une observation par exigence puis vérifie HTML/JSON/ZIP, y compris l’inclusion et la vérification des preuves hors moteur.
- L’intégration réseau reste sur un faux serveur local; aucune ressource externe n’est requise pour les tests.
- Les tests prouvent le contrat technique et la traçabilité; ils ne prouvent pas conformité, applicabilité légale ni couverture de tous les produits du marché.

## 7. Dépendances et portes

- Réutilise le modèle dossier et le gate de #817, readiness de #815 et corpus de #818; ne réimplémente pas leurs responsabilités.
- La validation juridique #811 doit confirmer le sens de III(a)/III(b), la frontière service/produit, les libellés publics et les exigences d’information avant toute sortie juridiquement qualifiée.
- L’issue mobile native #1275 et le checkout tiers #1277 sont des inventaires/artefacts consommateurs de ce contrat, mais ne bloquent pas le modèle initial.
- Critère de complétude : chaque artefact attendu est inspecté avec preuve, ou explicitement non pris en charge/hors moteur avec motif, responsable et action de revue. Aucun état par défaut ne compte comme couvert.
