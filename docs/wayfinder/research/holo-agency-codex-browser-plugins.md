# Codex, navigateur et plugins pour Holo Agency

Recherche du 19 décembre 2026. Sources officielles OpenAI consultées ce jour. Les fonctions dépendent de la plateforme, du déploiement et des réglages de l'espace de travail. Cette note décrit les capacités documentées, pas leur présence garantie chez chaque agence.

## Surfaces et architecture

Les plugins regroupent skills, serveurs MCP, interfaces facultatives et parfois hooks. Le catalogue public est commun à ChatGPT et Codex, alors que les marketplaces locales servent au développement et à la distribution d'équipe. Le format portable actuel place `plugin.json` à la racine. Le format `.codex-plugin/plugin.json` de notre dépôt reste pris en charge comme compatibilité. Source officielle [architecture](https://developers.openai.com/plugins/concepts/plugins) et [paquet](https://developers.openai.com/plugins/build/plugins).

Les plugins sont disponibles dans ChatGPT web et desktop, dans Codex de l'application desktop et dans le navigateur de plugins du CLI. La documentation actuelle indique que l'extension IDE ne prend pas les plugins en charge. Le MCP configuré séparément demeure possible dans le CLI et l'IDE. Source officielle [surfaces des plugins](https://learn.chatgpt.com/docs/plugins) et [MCP de Codex](https://developers.openai.com/codex/mcp).

Un skill décrit la séquence de travail et le résultat attendu. Le serveur MCP fournit les données, l'authentification et les actions contrôlées. Pour un service client partagé, la documentation recommande OAuth 2.1 avec identité et autorisation utilisateur au serveur. Notre `rgaa-mcp` local et le secret HTTP partagé n'apportent pas encore cette identité individuelle. Sources officielles [skills](https://developers.openai.com/plugins/concepts/skills) et [authentification](https://developers.openai.com/plugins/build/auth).

Une interface MCP Apps peut faciliter la revue d'un portefeuille, d'une comparaison avant/après ou d'une décision, avec les outils toujours utilisables sans interface. La ressource UI est fournie par le serveur MCP et communique avec l'hôte par le pont MCP Apps. Source officielle [UI MCP](https://developers.openai.com/plugins/build/chatgpt-ui).

## Navigateurs et ordinateur

Dans l'application ChatGPT desktop, Codex et ChatGPT peuvent utiliser l'extension Chrome ou d'autres navigateurs compatibles pour inspecter un onglet connecté, sous réserve des permissions du site. `@Chrome` choisit le profil connecté. `@Browser` choisit le navigateur intégré, dont la session est distincte. Le navigateur intégré n'est pas disponible dans Codex CLI ou l'extension IDE. Sources officielles [extension navigateur](https://learn.chatgpt.com/docs/chrome-extension) et [navigateur](https://learn.chatgpt.com/docs/browser).

Le mode développeur du navigateur donne accès au protocole Chrome DevTools pour le DOM, la console, le réseau et les profils de performance après activation et approbation explicite. Il convient à la reproduction d'une régression ou à l'inspection d'un site vivant. Il ne crée pas à lui seul une preuve Holo persistée. Source officielle [mode développeur](https://learn.chatgpt.com/docs/browser#developer-mode).

Computer Use peut manipuler une application graphique sur macOS ou Windows dans l'application desktop, avec permissions et contrôles d'application. Il convient aux interfaces sans API adaptée, par exemple un CMS client ou la vérification visuelle d'un PDF. Son fonctionnement dépend de la région et des règles de l'espace de travail. Source officielle [Computer Use](https://learn.chatgpt.com/docs/computer-use).

Dans Codex Cloud, Browser Use ou Computer Use peuvent inspecter une application lancée dans le cloud quand ils sont disponibles. Les tests Playwright conviennent aux vérifications reproductibles. Le navigateur desktop, le navigateur cloud et le navigateur d'audit Holo ont des sessions et permissions distinctes. Sources officielles [navigateur](https://learn.chatgpt.com/docs/browser) et [Computer Use](https://learn.chatgpt.com/docs/computer-use).

## Décisions pour le produit

| Besoin d'agence | Surface recommandée | Résultat à conserver |
|---|---|---|
| Diagnostic RGAA documenté | MCP Holo et navigateur Obscura | Identifiant d'audit, capture, critères et preuves |
| Comprendre une page authentifiée | `@Chrome` dans Codex desktop si autorisé | Observation datée, URL et périmètre |
| Reproduire un défaut visuel | `@Browser`, `@Chrome` ou navigateur Codex Cloud | Étapes, capture et résultat vérifié |
| Examiner réseau ou performance | Mode développeur après accord | Trace, URL et conditions de mesure |
| Corriger le composant source | Codex avec dépôt local ou cloud | Diff et tests |
| Répéter la vérification | Tests de dépôt et Playwright si pertinent | Résultat exécutable |
| Utiliser un CMS sans connecteur | Computer Use avec accès limité | Actions observées et validation humaine |

Première intégration utile : enrichir le skill Codex `agency` avec un choix conditionnel du navigateur, puis transmettre les observations à l'audit Holo et au correctif par un résumé structuré. Une interface MCP Apps et l'authentification OAuth individuelle viendront lorsque la revue multi-utilisateur et la publication du plugin l'exigeront. La disponibilité de Chrome et Computer Use doit être testée sur les machines des agences partenaires.
