# Les 23 critères à sonde partielle

Un critère est en **sonde partielle** quand un mécanisme est déclaré pour lui mais ne
couvre pas tous ses tests : il peut émettre `Fail` ou `NeedsReview`, jamais
`Pass` (invariant du registre : `pass` dans `outcomes` exige `coverage =
"complete"`). Ces 23 critères ne passent donc jamais automatiquement, et le
drapeau `audit_complete` reste faux tant qu'un humain ne les a pas tranchés.

Sources, à tenir à jour ensemble :

- `rgaa-rs/crates/rgaa-core/data/rgaa-4.1.2/mechanisms.toml` : mécanismes, couverture, issues possibles ;
- `rgaa-rs/crates/rgaa-core/data/rgaa-4.1.2/engine_plan.json` : ce que le déterministe et Holo devraient vérifier ;
- `rgaa-rs/crates/rgaa-core/data/rgaa-4.1.2/test_routes.json` : quels mécanismes le pipeline exécute et admet réellement ;
- tableau de statut : [architecture-audit-106-criteres.md](architecture-audit-106-criteres.md) §4 ;
- vue d'ensemble : [diagramme-traitement-106-criteres.md](diagramme-traitement-106-criteres.md).

Colonne **Vers « Couvert »** : *non* = le reste demande un jugement
(contexte, pertinence, équivalence) que ni une sonde ni un modèle ne peuvent
signer seuls ; *partiel* = une partie des tests pourrait devenir déterministe ;
*possible* = le manque est mesurable, une sonde comportementale plus complète
suffirait. C'est une estimation, pas un engagement.

## Ce que le pipeline exécute réellement

Être déclaré dans `mechanisms.toml` ne suffit pas pour qu'un mécanisme tourne :
il faut qu'une route de `test_routes.json` le cite. Le pipeline
(`rgaa-orchestrator/src/pipeline.rs`) n'exécute le snippet JS d'un critère
(`plan_snippets.rs`) que si une route du critère cite `gapfix-<critère>` ou l'un
des `probe-*` portés par ce snippet (`SNIPPET_PROBES`, `gap_fix_is_routed`), et
n'admet un résultat axe que si elle cite `axe-<critère>` (`admit_routed_results`).
La comparaison site (12.1, 12.2, 12.4, 12.5) ne dépend que du type d'audit.

Depuis #1140, toutes les sondes et règles axe décrites ici sont routées : les
sondes de 1.6, 3.3, 4.12, 4.13, 8.7, 10.9, 10.13, 11.3, 11.8, 12.11 et 13.3, le
balayage `keydown` de 4.12 et 12.9, les seconds mécanismes de 12.10 et
13.10–13.12, et `axe-3-3`, `axe-12-1`, `axe-12-4`, `axe-12-8`. Elles restent
`partial` : aucune ne produit de `Pass`. Le test
`every_registered_mechanism_is_routed_or_a_listed_exception` fait échouer la CI
si un mécanisme actif (hors `site`) n'est cité par aucune route sans figurer dans
sa liste d'exceptions (mécanismes hors de ce document, pas encore routés).

## Thèmes 1 à 4 : images, couleurs, médias

| Critère | Mécanismes | Pourquoi partielle | Ce qui manque | Vers « Couvert » |
|---|---|---|---|---|
| 1.6 | `probe-1-6-long-description-candidates` (review) | La sonde inventorie les descriptions détaillées candidates (`longdesc`, `aria-describedby`, lien ou bloc adjacent, `<details>`). | Décider si l'image a *besoin* d'une description détaillée (graphique, schéma) et si celle trouvée est pertinente. | non |
| 3.3 | `axe-3-3` (fail), `probe-3-3-graphic-contrast` (review) | `color-contrast` d'axe ne mesure que le texte (#256) ; la sonde relève les couleurs des bordures, icônes et focus. | Identifier quels éléments graphiques portent l'information, et mesurer le ratio sur le rendu (pixels), pas seulement sur les styles calculés. | partiel |
| 4.12 | `probe-4-12-nontemporal-keyboard-control` (fail, review), `probe-4-12-keydown-sweep` (fail) | `criterion_4_12_keyboard_coverage` vérifie sous Obscura qu'un `keydown` Tab annulé par un média produit `Fail` et qu'un balayage propre reste `NeedsReview`. | Prouver que chaque fonction du média non temporel est contrôlable ; le balayage synthétique ne prouve pas toutes les interactions clavier, et les pièges par refocus asynchrone restent hors de portée (la sonde de #802 ne couvre que 12.9). | possible |
| 4.13 | `probe-4-13-media-accessibility-inventory` (review) | Inventaire des lecteurs et de leurs attributs ARIA (nom, rôle, état). | Compatibilité réelle avec les technologies d'assistance des lecteurs personnalisés : un essai avec lecteur d'écran. | non |

## Thèmes 8 à 10 : langue, présentation

| Critère | Mécanismes | Pourquoi partielle | Ce qui manque | Vers « Couvert » |
|---|---|---|---|---|
| 8.7 | `probe-8-7-language-change-candidates` (review) | Repère les segments dont la langue détectée diverge du `lang` de l'ancêtre. | Les passages courts ou ambigus (noms propres, emprunts) ne se décident pas par détection de langue. | non |
| 10.9 | `probe-10-9-visual-cue-inventory` (review) | Inventorie les indices de forme, taille et position dans les styles calculés. | Décider qu'une information n'est donnée *que* par la forme ou la position : lecture visuelle et contexte. | non |
| 10.12 | `axe-10-12` (fail), `gapfix-10-12` (review) | axe ne voit que l'espacement forcé par `!important` dans un attribut `style`. La sonde injecte déjà les quatre espacements (hauteur de ligne 1,5, lettres 0,12 em, mots 0,16 em, paragraphes 2 em), puis ne relève que les débordements DOM (`overflow: hidden/clip`). | Comparer le rendu avant et après l'injection pour détecter une perte de contenu ou un chevauchement que le DOM ne montre pas. | possible |
| 10.13 | `probe-10-13-focus-hover-disclosure` (review) | Contrôle statique : compare les sélecteurs CSS `:hover` et `:focus` des feuilles de style ; ne déclenche ni survol, ni focus, ni Échap. | Essais réels : apparition au survol et au focus, maintien quand le pointeur passe sur le contenu, fermeture par Échap, persistance ; puis juger que le contenu ajouté est bien le contenu additionnel visé. | partiel |

## Thème 11 : formulaires

| Critère | Mécanismes | Pourquoi partielle | Ce qui manque | Vers « Couvert » |
|---|---|---|---|---|
| 11.3 | `probe-11-3-visible-accessible-labels` (fail, review) | Groupe les champs par `autocomplete` ou `name` et compare les étiquettes de chaque groupe (`aria-label` en repli) ; ne compare pas l'étiquette visible au nom accessible d'un même champ. | Décider que deux champs ont « la même fonction » quand `autocomplete`/`name` ne le disent pas : jugement sémantique. | non |
| 11.8 | `probe-11-8-list-grouping` (review) | Repère les listes longues sans `<optgroup label>`. | Décider que des items sont « de même nature » et que le regroupement est logique. | non |
| 11.11 | `gapfix-11-11` (review) | Relève `aria-describedby`, `aria-invalid` et `role=alert` sur les erreurs de saisie. | Provoquer les erreurs, puis juger que la suggestion de correction est utile. | non |

## Thème 12 : navigation

Les quatre critères de portée site (12.1, 12.2, 12.4, 12.5) comparent les
pages d'un même audit ; si l'échantillon est incomplet, un `Fail` observé
directement est conservé et les autres résultats deviennent `NeedsReview`
(#269, #270, `site_comparison.rs`).

| Critère | Mécanismes | Pourquoi partielle | Ce qui manque | Vers « Couvert » |
|---|---|---|---|---|
| 12.1 | `axe-12-1` (fail), `site-12-1-navigation-systems` (fail, review) | Les règles axe sont mono-page (#256) ; la comparaison site ne voit que les pages crawlées. | Un crawl qui couvre l'ensemble de pages, et la décision qu'un menu, un plan du site ou une recherche est bien un « système de navigation ». | partiel |
| 12.2 | `site-12-2-navigation-position` (fail, review) | Compare position et ordre du menu sur les pages crawlées (#270). | Même limite d'échantillon ; une variation volontaire (page d'accueil) relève du jugement. | partiel |
| 12.4 | `axe-12-4` (fail), `site-12-4-sitemap-access` (fail, review) | Règles axe mono-page (#256) ; présence et place du lien « plan du site » sur les pages crawlées. | Couverture de tout l'ensemble de pages ; vérifier que la page cible est bien un plan du site à jour. | partiel |
| 12.5 | `site-12-5-search-access` (fail, review) | Compare l'accès au champ de recherche sur les pages crawlées (#270). | Couverture de tout l'ensemble de pages. | partiel |
| 12.8 | `axe-12-8` (review, plafonné #279), `probe-12-8-tab-order` (review) | `tabindex > 0` n'est qu'un indice ; la sonde compare la séquence de tabulation aux coordonnées. | Juger que l'ordre est « cohérent » au regard de la lecture visuelle, notamment en mise en page multicolonne. | non |
| 12.9 | `probe-12-9-keyboard-trap` (review, fail), `probe-12-9-keydown-sweep` (fail), `probe-12-9-refocus-trap` (fail) | Tabulation répétée, balayage des `keydown` annulables et, après chargement, déplacement du focus vers le focusable suivant puis précédent pour repérer un refocus asynchrone (#802). | Le refocus n'est observé que pendant ~100 ms par élément et sur 40 focusables au plus ; la vraie touche Tab n'est pas simulée par Obscura ; la distinction avec une modale qui retient légitimement le focus reste humaine. | possible |
| 12.10 | `probe-12-10-listener-inventory` (review), `probe-12-10-single-key-shortcuts` (review) | Inventorie les écouteurs `keydown`/`keypress` (#272) et les raccourcis à une touche. | Prouver qu'un raccourci est désactivable, reconfigurable ou actif seulement au focus : essai réel. | partiel |
| 12.11 | `probe-12-11-supplemental-keyboard-access` (review) | Contrôle statique : inventorie les déclencheurs candidats (`aria-haspopup`, `aria-expanded`, `title`, `data-tooltip`, `role="tooltip"`) ; ne vérifie pas leur atteignabilité. | Tester au clavier l'atteignabilité du contenu, le déplacement vers lui et sa fermeture. | possible |

## Thème 13 : consultation

| Critère | Mécanismes | Pourquoi partielle | Ce qui manque | Vers « Couvert » |
|---|---|---|---|---|
| 13.3 | `probe-13-3-document-download-inventory` (review) | Inventorie les téléchargements de documents bureautiques (extension d'URL, attribut `download` ou type MIME déclaré). | Analyser le document lui-même (balisage, titre, langue d'un PDF) ou trouver la version accessible signalée. | partiel |
| 13.10 | `probe-13-10-listener-inventory` (review), `probe-13-10-gesture-alternatives` (review) | Inventorie les écouteurs pointeur multipoint, tracé et glisser (#272). | Prouver qu'une alternative à geste simple existe et fonctionne. | non |
| 13.11 | `probe-13-11-listener-inventory` (review), `probe-13-11-pointer-cancellation` (review) | Repère les actions sur `mousedown`/`pointerdown`/`touchstart` (#272). | Prouver que l'action est annulable ou réversible : essai réel. | partiel |
| 13.12 | `probe-13-12-listener-inventory` (review), `probe-13-12-motion-alternative` (review) | Repère `devicemotion`, `deviceorientation` et accéléromètre (#272). | Prouver qu'une alternative d'interface équivalente existe et que la détection de mouvement se désactive. | non |

## Sondes comportementales sous Obscura (#501)

Ce que des interactions synthétiques (focus, `keydown` Échap, `mouseenter`,
`pointerdown`/`pointermove`/`touchmove`/`mousedown`, jamais `click`) permettent
d'observer honnêtement sous Obscura 0.2.4, sur des fixtures sans action métier.
Preuve : `rgaa-rs/crates/rgaa-obscura/tests/criterion_behavioural_probes_coverage.rs`
(job `E2E (navigateur)`), qui vérifie aussi qu'aucune interaction n'a produit de
navigation, de soumission, de requête réseau, de fenêtre, d'écriture d'historique,
de stockage ou d’écriture de cookie (instrumentation de la page et journal du serveur de fixtures).

| Scénario | Fixtures | Classement | Ce qui est observé / limite |
|---|---|---|---|
| Annulation clavier : sortie Échap d'une modale | `12.9-modal-escape-exit-pass` | **démontré sous Obscura** | La modale disparaît au `keydown` Échap synthétique. Le verdict 12.9 reste à #264 (`probe-12-9-*`). |
| Annulation clavier : navigation Tab native | — | **review seulement** | Limite déclarée : Obscura n'a pas de navigation Tab native ; elle n'est pas simulée. Le parcours borné de 12.9 passe par CDP (#264). |
| Survol/focus 12.11 : apparition au survol | `12.11-keyboard-access-pass` / `-fail` | **démontré sous Obscura** | Seulement pour un affichage piloté par `mouseenter` en JavaScript ; un `:hover` purement CSS n'est pas déclenché par un événement synthétique. |
| Survol/focus 12.11 : atteignabilité au focus | `12.11-keyboard-access-pass` / `-fail` | **démontré sous Obscura**, avec une limite | Le contenu apparaît au focus dans la seule variante conforme. Limite : `focus()` d'Obscura 0.2.4 focalise aussi un `span` sans `tabindex` (un navigateur le refuse) ; l'atteignabilité se lit donc sur `tabIndex >= 0`, pas sur `document.activeElement`. |
| Survol/focus 12.11 : sortie Échap | `12.11-keyboard-access-pass` | **démontré sous Obscura** | Le contenu se masque au `keydown` Échap. |
| Gestes 13.10/13.11 : signal `pointerdown`/`pointermove`/`touchmove`/`mousedown` | `13.10-gesture-alternative-*`, `13.10-listener-inventory-fail`, `13.11-pointer-cancel-*`, `13.11-listener-inventory-fail` | **démontré sous Obscura** (signal), **review seulement** (équivalence) | Les événements sont reçus sans navigation, même sur `13.11-pointer-cancel-fail` dont le `onclick` navigue. L'équivalence fonctionnelle d'une alternative n'est pas prouvée : les mécanismes restent `partial` / `review`. |

Aucun scénario n'est classé **Chrome requis** : rien n'est donc déclaré
`engine = "chrome"`. Une capacité qui s'avérerait indisponible sous Obscura serait
d'abord documentée ici avec une fixture comparative Chrome (#502).

## Suivi

La checklist de suivi est sur l'issue #799 (une case par critère). Les pièges
clavier par refocus asynchrone sont repérés pour 12.9 depuis #802 ; pour 4.12,
ils restent une limite connue.

Passer un critère en « Couvert » demande, dans l'ordre :

1. un mécanisme `coverage = "complete"` avec `pass` dans `outcomes` et des
   fixtures `-pass`/`-fail` par test dans `mechanisms.toml` ;
2. une route `coverage = "complete"` qui cite ce mécanisme pour chaque test
   couvert dans `test_routes.json` : sans route, le pipeline n'exécute pas la
   sonde et écarte ses résultats, et `attach_complete_mechanism_passes`
   n'admet un `Pass` par test que sur une route complète qui cite
   `gapfix-<critère>` ou `axe-<critère>` ;
3. le nouveau mécanisme placé avant les sondes partielles du même critère
   dans `mechanisms.toml` (ou la sélection adaptée) : `probe_for` retient le
   premier mécanisme non axe du critère, et `probe_is_complete` en dépend ;
4. une vérification que le `Pass` est bien émis de bout en bout ;
5. la mise à jour de cette page, du tableau §4 et du décompte « 75 / 23 / 8 »
   des deux pages ci-dessus.
