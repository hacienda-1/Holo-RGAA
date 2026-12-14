# Wayfinder Map — PRD EAA secteur privé, profil e-commerce

> Label: `wayfinder:map` · GitHub: [#822](https://github.com/hacienda-1/Holo-RGAA/issues/822) · Local source of truth (non encore publiée dans le dépôt) · Source: `.orca/drops/PRD-holo-eaa-secteur-prive.md` v1.4 (PRD hors suivi Git).

## Destination

Une PRD EAA décision-ready : profil de lancement et exigences fonctionnelles cadrés, décisions produit séparées des points réservés au juriste, et chaque dépendance résiduelle suivie par un ticket ouvert. La carte se ferme quand ce chemin est explicite et que les tickets d'exécution portent le travail restant ; l'implémentation reste hors carte.

## Notes

- Domaine : extension EAA d'Annalysa / Holo-RGAA en France, premier profil e-commerce.
- Skills : `grilling` + `domain-modeling` pour les choix HITL ; `research` pour les faits locaux ou externes.
- Les affirmations juridiques restent sourcées et soumises à validation par un juriste ; aucune conclusion de conformité ou de certification automatique.
- Les recherches concurrentielles utilisent les sources primaires des éditeurs ; les questions réglementaires utilisent les textes et autorités officiels.
- Périmètre du dépôt public : ne publier aucun chiffre commercial non public.

### Décisions de cadrage prises au lancement

- L'e-commerce est le premier profil. EPUB et applications natives sont différés ; aucune couverture n'est promise avant une méthode dédiée.
- Télécommunications et médias audiovisuels restent des possibilités à réexaminer après le profil initial, sans promesse de prise en charge.
- Q-E6 (méthode DGCCRF) a été recherchée dans les sources officielles le 2026-12-10 : aucun protocole technique public comparable à la méthode RGAA n'a été trouvé ; le suivi est intégré à la veille réglementaire de la PRD.
- Comparaison code/PRD et première tranche d'implémentation effectuées : référentiel/profil e-commerce (IMPL-EAA-02), agrégation de readiness (IMPL-EAA-03), parcours (IMPL-EAA-04), modèle du dossier et gate conservateur (IMPL-EAA-05), et corpus de démonstration (IMPL-EAA-06). Voir la spécification et les tickets d'implémentation liés ci-dessous.
- Cette progression technique ne vaut ni validation juridique ni autorisation de publication : les mappings du référentiel restent incomplets et le gate bloque la sortie si la couverture requise manque.

## Decisions so far

<!-- Une ligne par ticket fermé : gist + lien vers le ticket qui porte le détail. -->

- [Paysage concurrentiel EAA](tickets/eaa-02-research-concurrence.md) : scans, monitoring, revue humaine, rapports et parcours d'achat existent déjà ; le dossier EAA par service/exigence reste une différenciation potentielle, pas une exclusivité démontrée. Rapport éditeur par éditeur sur la branche recherche liée au ticket.
- [Référentiel officiel du profil e-commerce EAA](tickets/eaa-01-research-referentiel-ecommerce.md) : mesurer le service consommateur de bout en bout, y compris information/support; le prestataire a aussi des obligations de correction, notification et coopération. Pas de référence EN 301 549 EAA identifiée au JOUE; la présomption liée aux spécifications techniques dans D. 412-59 doit être arbitrée par le juriste.
- [EAA-04 — assistance à la notification](tickets/eaa-04-grilling-notification-support.md) : Q-E8 tranchée pour E0 — gestion de notification hors produit, sans rappel, brouillon, détection de déclencheur ou envoi. C'est un choix de périmètre, pas une interprétation de l'obligation légale.

Les recherches EAA-01 et EAA-02 sont résolues avec rapports versionnés et liens de commits dans leurs tickets locaux. Les décisions ci-dessus cadrent la PRD sans prétendre clore les questions d'interprétation juridique.

## Frontier

Frontière en attente externe, à laisser ouverte : [Validation juridique du dossier EAA et de ses libellés](tickets/eaa-03-task-validation-juridique.md) (avis d'un juriste à désigner ; GitHub #811). Elle couvre notamment les libellés, les exemptions/charges disproportionnées, les preuves et durées, l'annexe V, les textes consolidés au 10 décembre 2026 et la portée de D. 412-59.

Décision produit explicitement différée : l'ordre et le niveau de mesure des profils banque/transport, puis l'intérêt d'un ticket télécom/audiovisuel, seront revus après le profil e-commerce (E0). Aucun engagement de couverture n'est pris pour ces profils.

## Delivery plan (hors carte de décision)

- [Spécification technique EAA e-commerce](../specs/eaa-ecommerce-implementation.md)
- Issues d'implémentation : #813–#821. #813 et #814 sont terminées ; #815–#818 restent ouverts pour readiness, parcours, gate/dossier et corpus ; #819–#820 restent ouverts avec leurs dépendances ; #821 est clos « not planned » pour E0, la gestion des notifications ayant été exclue du produit.
- La sortie juridiquement publiable reste verrouillée jusqu'à validation des libellés par le juriste et complétude des mappings/corpus exigés par la spécification.

## Not yet specified

- Le format des justificatifs d'applicabilité/exceptions reste subordonné à EAA-03 ; le ticket précise le retour attendu et le gate technique n'infère aucune exemption.
- L'ordre et la profondeur de banque/transport et l'opportunité d'un ticket télécom/audiovisuel sont reportés à la revue E0 ; pas de décision nécessaire au lancement du profil e-commerce.

## Out of scope

- La feuille de route d'implémentation est suivie séparément : [spécification technique EAA e-commerce](../specs/eaa-ecommerce-implementation.md) et [tickets EAA-01 à EAA-09](../specs/tickets/).
- Implémenter le plugin, le référentiel, l'agrégateur, les parcours ou le gate EAA dans la carte de décision.
- Auditer ou certifier juridiquement un opérateur ; le produit documente des mesures et leurs limites.
- EPUB et applications natives dans le premier profil ; aucune méthode dédiée n'est spécifiée.

## Closure

Le plan de décision est finalisé : périmètre e-commerce, décisions issues des recherches, frontière juridique, décision Q-E8 et feuille de route technique sont assignés et référencés. La carte Wayfinder est close comme plan ; EAA-03 (#811) et les issues d'implémentation actives restent ouvertes avec leurs dépendances. EAA-04 (#812) et IMPL-EAA-09 (#821) sont clos, la notification étant hors périmètre d'E0. La clôture ne constitue pas une validation juridique ni une déclaration de conformité.
