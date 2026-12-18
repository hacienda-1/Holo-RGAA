# 0008 — Statut et périmètre du RGESN retenus pour les contrôles d'éco-conception

- Statut : **accepté** (table rempli par recherche outillée le 2026-12-16, relu et accepté par le
  responsable du projet le 2026-12-17).
- Date : 2026-12-17
- Contexte d'origine : socle audits métiers (document interne),
  tickets #610 (cet ADR), #611 (contrôles), #612 (données RGESN)

## Contexte

La recherche n'avait pas confirmé le périmètre exact ni le statut réglementaire du RGESN. Un contrôle qui s'appuierait
sur la loi REEN ou sur le RGESN sans cette confirmation serait fragile, et une formulation juridique fausse dans un
rapport client engage l'agence. Cet ADR fixe ce qui est affirmé, avec ses sources, avant que du code ne le reprenne.

La table ci-dessous a été remplie le 2026-12-16 par recherche web outillée contre les sources primaires
(Légifrance, pages officielles Arcep/Arcom/MiNumEco). Chaque ligne cite son URL et sa date de consultation.

## Décision

1. **Référentiel de référence : RGESN version 2024** (Arcep + Arcom / ADEME, publié le 17 mai 2024,
   78 critères, 9 thématiques), en ligne sur ecoresponsable.numerique.gouv.fr. Les données du
   référentiel sont vendues dans `rgaa-rs/crates/rgaa-core/data/rgesn-2024/referentiel.json` avec
   la provenance embarquée, et le catalogue est chargé par `RgesnCatalog` (`rgaa-core/src/rgesn.rs`).
2. **Aucune conformité RGESN n'est affirmée par l'outil.** Le référentiel est une démarche
   volontaire ; la déclaration d'écoconception n'est requise que pour s'en prévaloir publiquement.
   L'outil produit des mesures et des statuts « à revoir » : aucun taux de conformité RGESN n'est
   calculé tant que la couverture de contrôles ne le porte pas (même discipline que le cap
   « partielle » du RGAA). Une réponse de l'équipe ne **propose** un verdict que ; seule une
   confirmation humaine le rend **établi**, avec provenance `declaration` explicite — c'est
   l'équipe qui affirme, pas l'outil.
3. **Périmètre v1** : cinq contrôles mesurés sur la capture réseau — `rgesn:6.1` (poids/requêtes,
   seuils de l'agence dans `seuils.toml`), `rgesn:6.3` (compression), `rgesn:4.8` (polices),
   `rgesn:5.1` (formats d'image, motif à examiner), `rgesn:6.7` (ressources statiques sur un
   même domaine). Les autres critères restent « à revoir » (découpage `a_decouper`, ou preuve
   hors de portée). Aucun contrôle n'affirme une conformité au-delà de ce que sa fiche autorise :
   un verdict **établi** exige une confirmation signée par la clé du relecteur, sinon la
   déclaration ne fait que proposer.
4. **Les obligations REEN adjacentes** (SNR des collectivités > 50 000 hab., indice de durabilité
   en commande publique) ne sont pas formulées dans les rapports clients tant qu'une relecture
   juridique qualifiée ne les a pas validées.

## Table remplie (2026-12-16)

| Question | Réponse | Source (URL, version, date de consultation) |
|---|---|---|
| Source officielle et version du référentiel à utiliser | **RGESN version 2024** (« Version 2 », page officielle indiquant « dernière mise à jour le 28 mai 2024 »), publié le 17 mai 2024 par l'Arcep et l'Arcom, en lien avec l'ADEME, avec la collaboration de la DINUM, de la CNIL et de l'Inria. **78 critères** en **9 thématiques** (Stratégie, Spécifications, Architecture, Contenus, UX/UI, Frontend, Backend, Hébergement, Algorithmie). Chaque critère porte un niveau de **difficulté** (faible/moyen/fort), un niveau de **priorité** (prioritaire/recommandé/modéré) et une **cible** avec conditions de non-applicabilité (« N/A si… »). Référentiel en ligne critère par critère (permaliens `/critere/<id>/`), PDF, et outils de déclaration (ODS/XLSX). Licence : CC BY-SA 4.0 (mentionnée dans le PDF Arcep) — compatible avec un vendoring des données. Version toujours actuelle au 2026-12-16 ; le journal des modifications du site officiel fait foi pour toute évolution. | Légifrance, art. 25 loi REEN : https://www.legifrance.gouv.fr/jorf/article_jo/JORFARTI000044327302 (consulté 2026-12-16) · Page officielle : https://ecoresponsable.numerique.gouv.fr/publications/referentiel-general-ecoconception (consulté 2026-12-16, mention « Version 2 … 28 mai 2024 ») · PDF Arcep : https://www.arcep.fr/uploads/tx_gspublication/referentiel_general_ecoconception_des_services_numeriques_version_2024.pdf (131 p., ISSN 2258-3106) · Annonce Arcep : https://www.arcep.fr/actualites/actualites-et-communiques/detail/n/environnement-rgesn-170524.html · Journal des modifications : https://ecoresponsable.numerique.gouv.fr/ressources/documents-reference/referentiel-general-ecoconception/journal-des-modifications/ |
| Ce qui est obligatoire | **L'application du RGESN n'est obligatoire pour personne.** L'article 25 de la loi REEN (codifié CPCE art. L. 38-5) mandate l'Arcep et l'Arcom pour *définir* le contenu du référentiel, rien de plus ; il n'impose son application à aucun acteur. La **déclaration d'écoconception** est le prérequis pour **se prévaloir publiquement** de l'application du référentiel (condition d'usage, pas obligation de publier). Obligations REEN *adjacentes* qui rendent le RGESN pertinent mais ne l'imposent pas : stratégie numérique responsable des communes/EPCI de plus de 50 000 habitants (art. 35 REEN, depuis le 1ᵉʳ janvier 2025) ; prise en compte de l'indice de durabilité par les acheteurs publics (arts. 15-16 REEN, depuis le 1ᵉʳ janvier 2026). Ces deux points de commande publique et de collectivité sont à confirmer par la personne qualifiée avant toute formulation client. | Légifrance art. 25 : https://www.legifrance.gouv.fr/jorf/article_jo/JORFARTI000044327302 (consulté 2026-12-16) ; texte L. 38-5 : la loi « définit le contenu d'un référentiel », sans obligation d'application · Page réglementation MiNumEco : https://ecoresponsable.numerique.gouv.fr/reglementation (consulté 2026-12-16) |
| Ce qui est recommandé | Le référentiel dans son ensemble, comme grille d'auto-évaluation volontaire ; en interne, ses 78 critères sont hiérarchisés en niveaux de **priorité** (prioritaire / recommandé / modéré) — classement interne du référentiel, sans portée légale. Le RGESN sert d'outil de référence aux acteurs soumis aux obligations REEN adjacentes (SNR des collectivités > 50 000 hab., indice de durabilité en commande publique). | Référentiel en ligne, champs « Priorité » de chaque critère : https://ecoresponsable.numerique.gouv.fr/publications/referentiel-general-ecoconception (consulté 2026-12-16) |
| Ce qui est facultatif | L'application du référentiel par les acteurs privés et publics qui ne veulent pas s'en prévaloir publiquement ; la publication d'une déclaration d'écoconception hors démarche de prévalence. | Légifrance art. 25 (consulté 2026-12-16) ; page officielle du référentiel (consulté 2026-12-16) |
| Acheteurs concernés (seuils, catégories à confirmer) | **À confirmer par la personne qualifiée** : (1) communes et EPCI de plus de 50 000 habitants — obligation de stratégie numérique responsable depuis le 1ᵉʳ janvier 2025, le RGESN étant l'outil de référence côté services numériques ; (2) acheteurs publics — indice de durabilité à prendre en compte dans les marchés informatiques depuis le 1ᵉʳ janvier 2026 (arts. 15-16 REEN). Les formulations exactes (seuils, catégories d'acheteurs, sanctions éventuelles) ne sont pas encore relues par une personne qualifiée et ne doivent pas apparaître dans un rapport client avant cette relecture. | Page réglementation MiNumEco : https://ecoresponsable.numerique.gouv.fr/reglementation (consulté 2026-12-16) · Analyse à relire : arts. 15, 16 et 35 de la loi n° 2021-1485 sur Légifrance |
| Périmètre retenu pour la première version | Dans l'ordre des tickets : **#611 d'abord** (F-AUD-8, contrôles de performance structurelle : poids total, nombre de requêtes, formats d'image, ressources tierces — mesures issues de la capture réseau #608, verdicts plafonnés « à revoir » tant que les seuils ne sont pas fournis par l'agence ou par un référentiel confirmé). **Puis #612** : référentiel RGESN vendu en données (`rgesn:…`, `QualifiedId`), chaque critère classé Automatique / Assisté / Irréductible comme les critères RGAA. Critères éligibles en Automatique ou Assisté en première version : ceux dont le moyen de contrôle est observable depuis le navigateur (thématiques Frontend, UX/UI, Contenus — ex. critère 2.5 responsive, affichage 1200 px) ou portés par la capture réseau. | Issues #611 et #612 ; capture réseau #608 (fermée) ; « Moyen de test ou de contrôle » de chaque critère du référentiel en ligne (consulté 2026-12-16) |
| Ce qui est exclu de la première version | Les critères dont la preuve n'est ni dans la page ni dans la capture réseau : **Stratégie** et **Spécifications** exigent des documents organisationnels (étude d'utilité, personas, profils matériels) ; la plupart se valident « dans la déclaration d'écoconception » et sont donc **Irréductibles** pour un audit automatisé sans document fourni ; **Backend** et **Algorithmie** (architecture serveur, IA, blockchain) ; **Hébergement** (PUE/WUE, indicateurs contractuels). Ces critères restent classés Irréductibles et sortent en « à revoir », jamais en conformité affirmée. | « Moyen de test ou de contrôle » des critères 1.1–2.6 et 8.x du référentiel en ligne (consulté 2026-12-16) |

## Décision

À écrire après relecture du tableau par une personne qualifiée et acceptation.

## Conséquences

- #611 et #612 sont débloqués : le contrôle de performance (#611) sert le critère `rgesn:6.1`
  en assisté, et le référentiel est chargé en données (`RgesnCatalog`, #612).
- Les formulations juridiques (obligations REEN adjacentes, acheteurs) restent relues par une
  personne qualifiée avant d'apparaître dans un rapport client.
- Les identifiants de critères (`rgesn:…`, type `QualifiedId`) ne sont créés qu'à partir de la
  source citée ci-dessus.
- L'outillage d'évaluation du référentiel (NumEcoDiag, outils ODS/XLSX officiels) n'est pas
  intégré : la déclaration d'écoconception reste un document humain.


## Amendement du 2026-12-18 (après relecture)

La décision n'est pas modifiée ; cet amendement lève une ambiguïté apparue à l'usage.

- **Verdicts établis par mesure.** Deux contrôles mesurent une règle que leur
  fiche énonce comme vérifiable depuis la capture (`rgesn:6.3` compression,
  `rgesn:4.8` polices — seuils cités mot pour mot dans la fiche). Pour ces
  deux-là, et eux seuls, une mesure complète peut rendre un verdict établi
  (`Conforme`/`NonConforme`) sans confirmation déclarative : la fiche ne
  demande aucun jugement humain pour trancher une fois la mesure complète.
  Les autres contrôles (`5.1`, `6.7`, `6.1`) ne concluent jamais seuls :
  5.1 et 6.7 ne lèvent au plus qu'un manquement ou un motif ; 6.1 reste plafonné
  « à revoir » tant que l'agence ne fixe pas ses seuils dans `seuils.toml`
  (`#611`). Ceci n'ouvre **aucun** droit à un taux de conformité : cinq
  contrôles sur 78 ne portent pas une assertion de conformité globale.
- **Le silence reste sans effet.** Une capture absente, vide, ou sans mesure
  exploitable rend « non évalué », jamais « sans objet » ni « conforme ».
- Le mapping des exigences est en rév. 4 : 78 critères découpés, 84 exigences (`a_decouper` vide) ; `1.3` se prononce sur la seule
  exigence validée par la fiche (le contact public), la vérification du nom du
  référent restant une citation du moyen de test.


### Complément du 2026-12-18 (contrôles 3.3 et 6.2)

Deux exigences supplémentaires du mapping (`ipv6@1`, `https@1`, `tls-1-3@1`,
`cache-nouvel-acces@1`) sont désormais servies par des contrôles déclarés.
La discipline d'honnêteté reste la même : HTTPS est conclu sur les URL
observées ; IPv6 et TLS 1.3 ne concluent que sur une preuve effectivement
collectée dans la capture (adresse distante, protocole négocié) ; la
réutilisation du cache n'est pas observable dans Obscura 0.2.4 et sort
toujours « à revoir » avec un motif explicite. Aucun de ces contrôles
n'invente de seuil ni de verdict.

### Complément du 2026-12-18 (mapping complet)

Le mapping couvre désormais les 78 critères : 84 exigences, chacune citant mot pour mot une
section de la fiche officielle, réparties selon le tri du drop (`page` → mesure, `projet` →
configuration, `déclaration` → déclaration). `a_decouper` est vide. Cela ne change pas la décision :
les critères sans contrôle ni déclaration restent « à revoir », et une mesure sans capture rend
« non évalué ». Le budget de 6.1 est modélisé en deux exigences (déclaration **et** mesure).
