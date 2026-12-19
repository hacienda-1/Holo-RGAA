# Structure du plugin inspirée des projets voisins

La [comparaison sourcée des quatre dépôts](../wayfinder/research/hc-plugins-seo-rgesn-rgaa.md) examine [Claude SEO](https://github.com/AgriciDaniel/claude-seo), [OpenSEO](https://github.com/every-app/open-seo), [Green Claude](https://github.com/Institut-du-Numerique-Responsable/green-claude) et [ultra11y](https://github.com/SocialGouv-OpenSource/ultra11y). Leurs descriptions sont celles des mainteneurs. Aucun code externe n'a été repris.

| Motif observé | Décision Holo | Raison |
|---|---|---|
| Un point d'entrée qui oriente vers des workflows spécialisés, chez Claude SEO | `/holo-agency:demarrer` et skills RGAA, RGESN, SEO/AEO/GEO | Les utilisateurs choisissent un objectif métier. Le moteur Rust reste commun. |
| Outils MCP et skills distincts, chez OpenSEO | `rgaa-mcp` pour les données et résultats, skills pour l'ordre des étapes | Les résultats sont vérifiables sans dépendre d'un prompt. |
| Règles détaillées chargées au besoin et limites explicites, chez Green Claude | Skills courts et références techniques existantes | Évite de charger les 78 critères RGESN ou 165 contrôles SEO dans chaque conversation. |
| Rapport daté, couverture et états de revue, chez ultra11y | Indiquer pages échantillonnées, critères revus et décisions humaines | Un audit assisté ne vaut pas une déclaration validée. |

Le premier incrément ajoute les skills `audit-rgesn` et `audit-seo-geo` à l'unique plugin actif `holo-agency`. `holo-prospection` reste listé comme exception historique. Tous les autres anciens plugins sont retirés des catalogues d'installation; leurs sources restent présentes, sans nouveau travail ni publication. Holo Agency lance directement le serveur `rgaa-mcp` et ne dépend d'aucun ancien plugin.

## Améliorations à valider sur une démonstration

1. Afficher les routes et états atteints, ainsi que ceux hors échantillon, dans le dossier RGAA. Reprendre des états Playwright d'une application connectée seulement si les preuves gardent URL, date et scénario.
2. Ajouter un diagnostic de préparation qui teste moteur, licence, capture réseau et accès Google sans lancer de collecte coûteuse.
3. Relier les rapports SEO, RGESN et RGAA au compte client par les identifiants d'actifs et de preuves, puis comparer deux passages.
4. Ajouter une vue de revue seulement lorsque les outils et l'identité par utilisateur permettent des décisions attribuables. Une interface MCP Apps peut servir à cette étape.

Les hooks automatiques de Green Claude et la collecte de mots-clés ou backlinks d'OpenSEO restent hors du premier incrément. Ils demandent des permissions ou sources de données supplémentaires. Les modèles de rapport externes et leurs règles ne sont pas copiés.
