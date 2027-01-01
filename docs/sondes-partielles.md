# Les critères à sonde partielle (23 listés, dont 12.11 promu)

Un critère est en **sonde partielle** quand un mécanisme est déclaré pour lui mais ne
couvre pas tous ses tests : il peut émettre `Fail` ou `NeedsReview`, jamais
`Pass` (invariant du registre : `pass` dans `outcomes` exige `coverage =
"complete"`). Cette page liste 23 critères ; 22 d'entre eux ne passent donc jamais
automatiquement, et le drapeau `audit_complete` reste faux tant qu'un humain ne les a
pas tranchés. **12.11 est la seule exception** : sa sonde comportementale `gapfix-12-11`
(#799) est `complete` et peut émettre `Pass`, mais seulement sur une preuve complète,
sinon `NeedsReview` (voir « Sonde comportementale de 12.11 » plus bas). Son mécanisme
`probe-12-11-supplemental-keyboard-access` reste partiel, d'où sa présence dans le tableau.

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

Depuis #1140, les mécanismes non-site listés ici sont cités par les routes
actuelles ; ils restent `partial` et ne produisent aucun `Pass` (sauf `gapfix-12-11`,
complet, qui est routé avant l'inventaire statique de 12.11). Les comparaisons
`site-*` des critères 12.1, 12.2, 12.4 et 12.5 sont exécutées hors de
`test_routes.json`, selon le type d'audit. Le test
`every_registered_mechanism_is_routed_or_a_listed_exception` fait échouer la CI
si un mécanisme actif hors site n'est ni routé ni inscrit parmi les exceptions.

## Critères, mécanismes et limites

`Mécanismes routés` désigne les identifiants présents dans `test_routes.json`.
Les mécanismes `site-*` sont exécutés par la comparaison de pages de l'audit et
ne figurent pas dans ce fichier de routes. Tous les mécanismes ci-dessous ont
`coverage = "partial"` dans `mechanisms.toml`, sauf `gapfix-12-11` (`complete`, #799).

## Thèmes 1 à 4 : images, couleurs, médias

| Critère | Mécanismes routés / hors routes | Couverture | Pourquoi partielle | Ce qui manque | Vers « Couvert » |
|---|---|---|---|---|---|
| 1.6 | `probe-1-6-long-description-candidates` | partial | Inventorie les descriptions détaillées candidates (`longdesc`, `aria-describedby`, lien ou bloc adjacent, `<details>`), sans juger leur nécessité ni leur pertinence. | Décider si l'image a besoin d'une description détaillée (graphique, schéma) et si celle trouvée est pertinente. | non |
| 3.3 | `axe-3-3`, `probe-3-3-graphic-contrast` | partial | Axe ne mesure que le contraste du texte (#256) ; la sonde relève les couleurs de bordures, icônes et focus. | Identifier les éléments graphiques porteurs d'information et mesurer leur ratio sur le rendu en pixels. | partiel |
| 4.12 | `probe-4-12-nontemporal-keyboard-control`, `probe-4-12-keydown-sweep` | partial | Sous Obscura, un `keydown` Tab annulé par un média produit `Fail`, mais un balayage propre reste `NeedsReview` ; le balayage synthétique ne couvre pas toutes les interactions. | Prouver que chaque fonction du média non temporel est contrôlable ; la sonde #264 (livrée par #282) est en place ; la complétion est bloquée par l'absence de navigation Tab native sous Obscura. | possible, exige Tab natif |
| 4.13 | `probe-4-13-media-accessibility-inventory` | partial | Inventorie les lecteurs et leurs attributs ARIA (nom, rôle, état), sans tester leur usage avec une technologie d'assistance. | Essayer les lecteurs personnalisés avec un lecteur d'écran. | non |

## Thèmes 8 à 10 : langue, présentation

| Critère | Mécanismes routés / hors routes | Couverture | Pourquoi partielle | Ce qui manque | Vers « Couvert » |
|---|---|---|---|---|---|
| 8.7 | `probe-8-7-language-change-candidates` | partial | Repère les segments dont la langue détectée diverge du `lang` de l'ancêtre. | Les passages courts ou ambigus (noms propres, emprunts) ne se décident pas par détection de langue. | non |
| 10.9 | `probe-10-9-visual-cue-inventory` | partial | Inventorie les indices de forme, taille et position dans les styles calculés, sans établir ce qui porte l'information. | Décider qu'une information n'est donnée que par la forme ou la position, ce qui demande lecture visuelle et contexte. | non |
| 10.12 | `axe-10-12`, `gapfix-10-12` | partial | Axe repère certains styles d'espacement forcés ; la sonde injecte les quatre espacements requis mais ne relève que les débordements DOM. | Comparer le rendu en pixels avant et après l'injection pour détecter perte de contenu ou chevauchement ; Obscura ne fait pas cette comparaison aujourd'hui. | possible |
| 10.13 | `probe-10-13-focus-hover-disclosure` | partial | Compare statiquement les sélecteurs CSS `:hover` et `:focus`, sans déclencher survol, focus ou Échap. | Tester l'apparition, le maintien sous le pointeur et la fermeture par Échap, puis juger que le contenu est bien celui qui est visé. | partiel |

## Thème 11 : formulaires

| Critère | Mécanismes routés / hors routes | Couverture | Pourquoi partielle | Ce qui manque | Vers « Couvert » |
|---|---|---|---|---|---|
| 11.3 | `probe-11-3-visible-accessible-labels` | partial | Groupe les champs par `autocomplete` ou `name` et compare les étiquettes du groupe, sans comparer le libellé visible au nom accessible du champ. | Décider que deux champs ont la même fonction quand `autocomplete`/`name` ne le précisent pas : jugement sémantique. | non |
| 11.8 | `probe-11-8-list-grouping` | partial | Repère les listes longues sans `<optgroup label>`. | Décider que des items sont de même nature et que leur regroupement est logique. | non |
| 11.11 | `gapfix-11-11` | partial | Repère `aria-describedby`, `aria-invalid` et `role=alert` liés aux erreurs de saisie, sans déclencher une erreur. | Provoquer les erreurs et juger si la suggestion de correction est utile. | non |

## Thème 12 : navigation

Les quatre critères de portée site (12.1, 12.2, 12.4, 12.5) comparent les
pages d'un même audit ; si l'échantillon est incomplet, un `Fail` observé
directement est conservé et les autres résultats deviennent `NeedsReview`
(#269, #270, `site_comparison.rs`).

| Critère | Mécanismes routés / hors routes | Couverture | Pourquoi partielle | Ce qui manque | Vers « Couvert » |
|---|---|---|---|---|---|
| 12.1 | Routé : `axe-12-1` ; hors routes : `site-12-1-navigation-systems` | partial | Axe ne couvre que la page (#256) ; la comparaison de site ne voit que les pages crawlées. | Un crawl exhaustif et la décision qu'un menu, un plan du site ou une recherche constitue un système de navigation. | partiel |
| 12.2 | Hors routes : `site-12-2-navigation-position` | partial | Compare la position et l'ordre du menu uniquement sur les pages crawlées (#270). | Couvrir toutes les pages ; une variation volontaire (par exemple la page d'accueil) relève du jugement. | partiel |
| 12.4 | Routé : `axe-12-4` ; hors routes : `site-12-4-sitemap-access` | partial | Axe ne couvre que la page (#256) ; la comparaison repère la présence et la place du lien vers le plan du site. | Couvrir toutes les pages et vérifier que la cible est un plan du site à jour. | partiel |
| 12.5 | Hors routes : `site-12-5-search-access` | partial | Compare l'accès au champ de recherche uniquement sur les pages crawlées (#270). | Couvrir toutes les pages de l'audit. | partiel |
| 12.8 | `axe-12-8`, `probe-12-8-tab-order` | partial | `tabindex > 0` n'est qu'un indice ; la sonde compare la séquence de tabulation aux coordonnées. | Juger si l'ordre est cohérent avec la lecture visuelle, notamment en mise en page multicolonne. | non (sonde traitée dans #802) |
| 12.9 | `probe-12-9-keyboard-trap`, `probe-12-9-keydown-sweep`, `probe-12-9-refocus-trap` | partial | Vérifie les balayages `keydown` et le refocus asynchrone après chargement (#802), mais pas la vraie navigation Tab ; le refocus est borné à ~100 ms et 40 focusables. | Simuler la navigation Tab et distinguer un piège d'une modale qui retient légitimement le focus ; complétion bloquée par l'absence de navigation Tab native sous Obscura (la sonde #264, livrée par #282, est en place). | possible, exige Tab natif |
| 12.10 | `probe-12-10-listener-inventory`, `probe-12-10-single-key-shortcuts` | partial | Inventorie les écouteurs `keydown`/`keypress` (#272) et les raccourcis à une touche. | Essayer si le raccourci est désactivable, reconfigurable ou limité au focus. | partiel |
| 12.11 | `gapfix-12-11` (complet, #799), `probe-12-11-supplemental-keyboard-access` | **complete** | Plus partielle : `gapfix-12-11` est une sonde comportementale qui peut émettre `Pass`, `Fail` ou `NeedsReview` (voir « Sonde comportementale de 12.11 » plus bas). Le mécanisme `probe-12-11-supplemental-keyboard-access` reste l'inventaire statique, en revue seulement. | Le « si nécessaire » du critère et un contenu affiché par un `:hover` CSS seul restent non vérifiés (limite acceptée par le propriétaire le 30/12/2026) : ils donnent `NeedsReview`, jamais `Pass`. | **fait** (sous réserve des limites ci-dessous) |

## Thème 13 : consultation

| Critère | Mécanismes routés / hors routes | Couverture | Pourquoi partielle | Ce qui manque | Vers « Couvert » |
|---|---|---|---|---|---|
| 13.3 | `probe-13-3-document-download-inventory` | partial | Inventorie les téléchargements de documents bureautiques (extension d'URL, attribut `download` ou type MIME déclaré). | Analyser le document lui-même (balisage, titre, langue d'un PDF) ou trouver la version accessible signalée. | partiel |
| 13.10 | `probe-13-10-listener-inventory`, `probe-13-10-gesture-alternatives` | partial | Inventorie les écouteurs pointeur multipoint, tracé et glisser (#272), sans prouver l'équivalence d'une alternative. | Prouver qu'une alternative à geste simple existe et fonctionne. | non |
| 13.11 | `probe-13-11-listener-inventory`, `probe-13-11-pointer-cancellation` | partial | Repère les actions sur `mousedown`/`pointerdown`/`touchstart` (#272), mais ne peut pas établir la réversibilité de l'action. | Essayer que l'action soit annulable ou réversible. | partiel |
| 13.12 | `probe-13-12-listener-inventory`, `probe-13-12-motion-alternative` | partial | Repère `devicemotion`, `deviceorientation` et l'accéléromètre (#272). | Prouver qu'une alternative d'interface équivalente existe et que la détection de mouvement peut être désactivée. | non |

Avec la définition actuelle de la checklist #799, les critères marqués `non`
ne peuvent pas être cochés par une automatisation complète seule : le reste
exige une décision humaine. Il faut redéfinir ce que signifie « Couvert » pour
ces critères, ou les retirer de cette checklist.

## Sonde comportementale de 12.11 (#799)

`gapfix-12-11` (`js-behavioural`, Obscura, `coverage = "complete"`, issues `pass` / `fail` / `review`) est
routée avant `probe-12-11-supplemental-keyboard-access` pour le test 12.11.1. Elle envoie à chaque
élément visible un `mouseenter` synthétique (aux déclencheurs candidats `aria-haspopup`,
`aria-expanded`, `title`, `data-tooltip` ou à gestionnaire `onmouseenter`/`onmouseover`, aussi un
`mouseover`), relève ce qui apparaît, puis rejoue le scénario au focus et à `keydown` Échap. Jamais de `click`.

| Résultat | Condition |
|---|---|
| `Fail` | un contenu apparaît au survol mais le déclencheur n'est pas focalisable (`tabIndex < 0`, ni natif, sans `tabindex` explicite) et aucun de ses descendants focalisables n'existe ; le contenu n'apparaît pas au focus ; un contrôle cliquable non natif du contenu révélé (`onclick`, sans `tabindex`, rôle ni gestionnaire clavier) est hors de portée du clavier |
| `NeedsReview` | une règle `:hover` d'une feuille lisible, **quelle que soit la propriété** (`max-height`, `clip-path`, `transform`, `overflow`…, y compris dans `@media`), vise un déclencheur candidat, un descendant, un ancêtre ou un frère de celui-ci ; une feuille n'est pas lisible (CSSOM cross-origin, `@import` ou `<link>` sans feuille) ; un déclencheur marqué (`aria-haspopup`, `aria-expanded`, `title`, `data-tooltip`, gestionnaire de survol) ne révèle aucun contenu observable (infobulle native, affichage à l'activation) ; le focus révèle un autre contenu que le survol (mêmes nœuds ou même texte non vide, une fois écartés les conteneurs communs : un seul nœud partagé ne suffit pas) ; un déclencheur non focalisable dont les descendants focalisables (`focusin` remonté) ne révèlent pas le même contenu ; un contrôle du contenu révélé dont l'atteinte au clavier n'est pas établie (`tabindex` négatif, rôle ou gestionnaire clavier sans focalisation) ; un contenu ne se masque pas à Échap ou le contenu au survol n'est jamais refermé ; `tabindex` négatif explicite, même sur un élément natif ; page de plus de 2 000 éléments ou 800 composants visibles ; aucun déclencheur exploitable |
| `Pass` | au moins un affichage observé, focalisable (ou ouvert par un descendant focalisable), même contenu au focus qu'au survol, contrôles du contenu révélé atteignables au clavier, masqué par Échap, et aucune des conditions de revue ci-dessus |

Limites qui restent acceptées (décision du propriétaire du 30/12/2026) : le « si nécessaire » du critère
n'est pas évalué ; le contenu affiché par un `:hover` CSS seul n'est pas déclenché par un événement
synthétique (d'où la revue dès qu'une règle `:hover` de ce type existe) ; seuls les écouteurs posés
sur l'élément lui-même sont déclenchés, pas une délégation d'événements, ni un affichage différé par
minuterie ; un contrôle du contenu révélé dont le clic n'est posé que par `addEventListener` n'est
pas détectable. Un `Fail` reste émis malgré un `:hover` CSS, puisque la défaillance est observée.
Un `Pass` vaut validation de conformité : tout ce que la sonde ne peut pas prouver est `NeedsReview`.
Preuve : fixtures `12.11-t1-disclosure-*` (`-pass`, `-fail`, `-hover-css`, `-hover-maxheight`,
`-focus-other-content-review`, `-wrapper-pass`, `-wrapper-review`, `-inner-control-fail`), harnais jsdom
`rgaa-rules/tests/js/behavioural_12_11_check.js` et test
`rgaa-obscura/tests/criterion_12_11_coverage.rs` (job `E2E (navigateur)`).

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
| Annulation clavier : sortie Échap d'une modale | `12.9-modal-escape-exit-pass` | **démontré sous Obscura** | La modale disparaît au `keydown` Échap synthétique. Le verdict 12.9 reste partiel (`probe-12-9-*`, #264 livrée par #282). |
| Annulation clavier : navigation Tab native | — | **review seulement** | Limite déclarée : Obscura n'a pas de navigation Tab native ; elle n'est pas simulée. Le parcours borné de 12.9 passe par CDP (#264, livré par #282). |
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
5. la mise à jour de cette page, du tableau §4 et du décompte « 76 / 22 / 8 »
   des deux pages ci-dessus.
