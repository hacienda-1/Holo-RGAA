# Les 23 critères à sonde partielle

Un critère est en **sonde partielle** quand un mécanisme raccordé existe mais ne
couvre pas tous ses tests : il peut émettre `Fail` ou `NeedsReview`, jamais
`Pass` (invariant du registre : `pass` dans `outcomes` exige `coverage =
"complete"`). Ces 23 critères ne passent donc jamais automatiquement, et le
drapeau `audit_complete` reste faux tant qu'un humain ne les a pas tranchés.

Sources, à tenir à jour ensemble :

- `rgaa-rs/crates/rgaa-core/data/rgaa-4.1.2/mechanisms.toml` : mécanismes, couverture, issues possibles ;
- `rgaa-rs/crates/rgaa-core/data/rgaa-4.1.2/engine_plan.json` : ce que le déterministe et Holo devraient vérifier ;
- tableau de statut : [architecture-audit-106-criteres.md](architecture-audit-106-criteres.md) §4 ;
- vue d'ensemble : [diagramme-traitement-106-criteres.md](diagramme-traitement-106-criteres.md).

Colonne **Vers « Couvert »** : *non* = le reste demande un jugement
(contexte, pertinence, équivalence) que ni une sonde ni un modèle ne peuvent
signer seuls ; *partiel* = une partie des tests pourrait devenir déterministe ;
*possible* = le manque est mesurable, une sonde comportementale plus complète
suffirait. C'est une estimation, pas un engagement.

## Thèmes 1 à 4 : images, couleurs, médias

| Critère | Mécanismes | Pourquoi partielle | Ce qui manque | Vers « Couvert » |
|---|---|---|---|---|
| 1.6 | `probe-1-6-long-description-candidates` (review) | La sonde inventorie les descriptions détaillées candidates (`longdesc`, `aria-describedby`, lien ou bloc adjacent, `<details>`). | Décider si l'image a *besoin* d'une description détaillée (graphique, schéma) et si celle trouvée est pertinente. | non |
| 3.3 | `axe-3-3` (fail), `probe-3-3-graphic-contrast` (review) | `color-contrast` d'axe ne mesure que le texte (#256) ; la sonde relève les couleurs des bordures, icônes et focus. | Identifier quels éléments graphiques portent l'information, et mesurer le ratio sur le rendu (pixels), pas seulement sur les styles calculés. | partiel |
| 4.12 | `probe-4-12-nontemporal-keyboard-control` (fail, review), `probe-4-12-keydown-sweep` (fail) | Les sondes détectent un contrôle absent au clavier ou un `keydown` annulable bloquant. | Prouver que chaque fonction du média non temporel est contrôlable ; les pièges par refocus asynchrone restent hors de portée (#264). | possible |
| 4.13 | `probe-4-13-media-accessibility-inventory` (review) | Inventaire des lecteurs et de leurs attributs ARIA (nom, rôle, état). | Compatibilité réelle avec les technologies d'assistance des lecteurs personnalisés : un essai avec lecteur d'écran. | non |

## Thèmes 8 à 10 : langue, présentation

| Critère | Mécanismes | Pourquoi partielle | Ce qui manque | Vers « Couvert » |
|---|---|---|---|---|
| 8.7 | `probe-8-7-language-change-candidates` (review) | Repère les segments dont la langue détectée diverge du `lang` de l'ancêtre. | Les passages courts ou ambigus (noms propres, emprunts) ne se décident pas par détection de langue. | non |
| 10.9 | `probe-10-9-visual-cue-inventory` (review) | Inventorie les indices de forme, taille et position dans les styles calculés. | Décider qu'une information n'est donnée *que* par la forme ou la position : lecture visuelle et contexte. | non |
| 10.12 | `axe-10-12` (fail), `gapfix-10-12` (review) | axe ne voit que l'espacement forcé par `!important` dans un attribut `style` ; la sonde ne détecte pas tout rognage. | Injecter les quatre espacements (hauteur de ligne 1,5, lettres 0,12 em, mots 0,16 em, paragraphes 2 em) et comparer le rendu avant et après pour détecter perte ou chevauchement. | possible |
| 10.13 | `probe-10-13-focus-hover-disclosure` (review) | Déclenche survol et focus, essaie Échap et le survol du contenu additionnel. | Couvrir tous les déclencheurs et la persistance ; juger que le contenu ajouté est bien le contenu additionnel visé. | partiel |

## Thème 11 : formulaires

| Critère | Mécanismes | Pourquoi partielle | Ce qui manque | Vers « Couvert » |
|---|---|---|---|---|
| 11.3 | `probe-11-3-visible-accessible-labels` (fail, review) | Compare les étiquettes visibles et accessibles des champs. | Décider que deux champs ont « la même fonction » et donc doivent porter la même étiquette : jugement sémantique. | non |
| 11.8 | `probe-11-8-list-grouping` (review) | Repère les listes longues sans `<optgroup label>`. | Décider que des items sont « de même nature » et que le regroupement est logique. | non |
| 11.11 | `gapfix-11-11` (review) | Relève `aria-describedby`, `aria-invalid` et `role=alert` sur les erreurs de saisie. | Provoquer les erreurs, puis juger que la suggestion de correction est utile. | non |

## Thème 12 : navigation

Les quatre critères de portée site (12.1, 12.2, 12.4, 12.5) comparent les
pages d'un même audit ; un échantillon incomplet rétrograde le verdict en
`NeedsReview` (#269, #270).

| Critère | Mécanismes | Pourquoi partielle | Ce qui manque | Vers « Couvert » |
|---|---|---|---|---|
| 12.1 | `axe-12-1` (fail), `site-12-1-navigation-systems` (fail, review) | Les règles axe sont mono-page (#256) ; la comparaison site ne voit que les pages crawlées. | Un crawl qui couvre l'ensemble de pages, et la décision qu'un menu, un plan du site ou une recherche est bien un « système de navigation ». | partiel |
| 12.2 | `site-12-2-navigation-position` (fail, review) | Compare position et ordre du menu sur les pages crawlées (#270). | Même limite d'échantillon ; une variation volontaire (page d'accueil) relève du jugement. | partiel |
| 12.4 | `axe-12-4` (fail), `site-12-4-sitemap-access` (fail, review) | Règles axe mono-page (#256) ; présence et place du lien « plan du site » sur les pages crawlées. | Couverture de tout l'ensemble de pages ; vérifier que la page cible est bien un plan du site à jour. | partiel |
| 12.5 | `site-12-5-search-access` (fail, review) | Compare l'accès au champ de recherche sur les pages crawlées (#270). | Couverture de tout l'ensemble de pages. | partiel |
| 12.8 | `axe-12-8` (review, plafonné #279), `probe-12-8-tab-order` (review) | `tabindex > 0` n'est qu'un indice ; la sonde compare la séquence de tabulation aux coordonnées. | Juger que l'ordre est « cohérent » au regard de la lecture visuelle, notamment en mise en page multicolonne. | non |
| 12.9 | `probe-12-9-keyboard-trap` (review, fail), `probe-12-9-keydown-sweep` (fail) | Tabulation répétée et balayage des `keydown` annulables. | Les pièges par refocus asynchrone (#264, ouverte), et la distinction avec une modale qui retient légitimement le focus. | possible |
| 12.10 | `probe-12-10-listener-inventory` (review), `probe-12-10-single-key-shortcuts` (review) | Inventorie les écouteurs `keydown`/`keypress` (#272) et les raccourcis à une touche. | Prouver qu'un raccourci est désactivable, reconfigurable ou actif seulement au focus : essai réel. | partiel |
| 12.11 | `probe-12-11-supplemental-keyboard-access` (review) | Vérifie que le contenu additionnel au survol ou au focus est atteignable dans l'ordre DOM. | Atteindre réellement ce contenu au clavier et l'utiliser. | possible |

## Thème 13 : consultation

| Critère | Mécanismes | Pourquoi partielle | Ce qui manque | Vers « Couvert » |
|---|---|---|---|---|
| 13.3 | `probe-13-3-document-download-inventory` (review) | Inventorie les téléchargements de documents bureautiques (extension d'URL, attribut `download` ou type MIME déclaré). | Analyser le document lui-même (balisage, titre, langue d'un PDF) ou trouver la version accessible signalée. | partiel |
| 13.10 | `probe-13-10-listener-inventory` (review), `probe-13-10-gesture-alternatives` (review) | Inventorie les écouteurs pointeur multipoint, tracé et glisser (#272). | Prouver qu'une alternative à geste simple existe et fonctionne. | non |
| 13.11 | `probe-13-11-listener-inventory` (review), `probe-13-11-pointer-cancellation` (review) | Repère les actions sur `mousedown`/`pointerdown`/`touchstart` (#272). | Prouver que l'action est annulable ou réversible : essai réel. | partiel |
| 13.12 | `probe-13-12-listener-inventory` (review), `probe-13-12-motion-alternative` (review) | Repère `devicemotion`, `deviceorientation` et accéléromètre (#272). | Prouver qu'une alternative d'interface équivalente existe et que la détection de mouvement se désactive. | non |

## Suivi

Les issues de suivi existantes sont citées dans les tableaux ; parmi elles,
seule #264 (pièges clavier par refocus asynchrone, 4.12 et 12.9) reste
ouverte. Un critère passe en « Couvert » seulement quand un mécanisme
`coverage = "complete"` avec fixtures `-pass`/`-fail` par test est ajouté à
`mechanisms.toml` : mettre alors à jour cette page, le tableau §4 et le
décompte « 75 / 23 / 8 » des deux pages ci-dessus.
