# Validation juridique du dossier EAA et de ses libellés

- Label: `wayfinder:task` (HITL — juriste requis)
- Status: open · Assignee: (juriste à désigner)
- GitHub: [#811](https://github.com/hacienda-1/Holo-RGAA/issues/811)
- Blocks: validation juridique avant toute sortie juridiquement publiable (IMPL-EAA-03/#815, IMPL-EAA-05/#817, IMPL-EAA-07/#819, IMPL-EAA-09/#821)
- Blocked by: retour d'un juriste (attente externe)

## Question

Un juriste valide-t-il les libellés et limites du dossier d'évaluation e-commerce EAA, la séparation entre applicabilité et mesure, les exemptions et charges disproportionnées, les pièces à conserver et leurs durées, ainsi que l'information destinée à l'annexe V ? Retour attendu : formulations autorisées/interdites, points à faire apparaître dans le dossier, et réserves d'interprétation. Aucune case « conforme », certification ou conclusion d'exemption ne doit être admise sans base documentée. Attacher ou référencer l'avis du juriste sans y inclure de données client.

L'avis doit aussi couvrir les textes consolidés au 10 décembre 2026 : le décret n° 2026-883 et la nouvelle définition de « prestataire de services » (D. 412-50-1), les obligations du prestataire en cas de non-conformité (D. 412-57), et la portée du D. 412-59 français sur les spécifications techniques face à l'article 15 de la directive. Le rapport de recherche réglementaire signale une possible divergence d'interprétation sur la présomption ; ne pas transformer cette recherche en conclusion juridique.

## Résolution

**Revue interne documentée le 30 décembre 2026.** [Analyse EAA-03 et sources](../research/eaa-03-analyse-juridique-provisoire.md). Elle porte sur le service de commerce électronique en France, la distinction entre constat technique et applicabilité, les obligations du prestataire, l'information de l'annexe V et les conditions d'une éventuelle présomption.

- **Libellés utilisables pour le dossier technique** : observation datée sur un parcours et des contrôles identifiés, preuve ou revue manquante, applicabilité à établir ou décision de l'opérateur documentée. Le dossier peut être construit et remis comme relevé technique sans attendre un juriste.
- **Libellés exclus de la génération automatique** : « conforme EAA », « certifié accessible », « exemption accordée », « charge disproportionnée démontrée » et « présumé conforme ». Une référence RGAA, WCAG ou EN 301 549 seule ne fonde pas ces conclusions.
- **À établir pour chaque prestataire avant une information publique** : périmètre et acteurs du service, faits étayant une éventuelle dispense ou dérogation, exactitude des mesures et corrections, informations de l'annexe V et modalités accessibles de consultation. La portée de D. 412-59 pour une spécification technique et certains montages de place de marché reste une question d'interprétation du cas.

Cette revue permet l'avancement technique ; elle ne constitue pas l'avis du juriste demandé pour une conclusion juridique destinée au public. Le ticket reste ouvert pour ce périmètre précis.

## Avancement technique

Le ticket IMPL-EAA-05 ajoute un modèle de dossier et un gate de complétude technique conservateur. La revue interne ci-dessus fixe les formulations prudentes du dossier technique ; elle ne permet pas de présenter une conformité, une certification, une exemption ou une présomption. Une sortie portant une telle conclusion reste hors du périmètre validé.
