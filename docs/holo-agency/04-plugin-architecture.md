# Architecture des plugins

`rgaa-mcp` expose le moteur Rust. Claude Desktop le charge depuis l'extension `.mcpb`. Claude Code charge `holo-agency`, qui dépend de `rgaa-compte`, lui-même dépendant de `rgaa-accessibility`. Codex charge `rgaa-codex`, dont le skill `agency` utilise le même serveur MCP.

Le portefeuille Compte réside dans l'instance PostgreSQL de l'agence et demande `RGAA_COMPTE_BASE_URL` et `RGAA_COMPTE_API_KEY`. Les audits locaux restent sur la machine tant qu'ils ne sont pas transférés. Une conversation entre hôtes ne se synchronise pas automatiquement. Le résumé de passage est donc une étape explicite.

L'authentification HTTP MCP utilise aujourd'hui un secret partagé et ne distingue pas chaque appelant. La gestion des rôles doit être conçue au niveau de l'espace agence avant de promettre des autorisations individuelles.

Les recherches sur [Codex, Chrome et les plugins](../wayfinder/research/holo-agency-codex-browser-plugins.md) et sur [les surfaces Claude](../wayfinder/research/hc-claude-surfaces-agence.md) précisent une couche d'observation facultative. Le navigateur ou Computer Use peut explorer une page connectée ou reproduire un défaut. Les outils Holo restent responsables des résultats d'audit structurés et de leur persistance. Une interface MCP Apps serait utile pour examiner des preuves ou valider un livrable, après stabilisation des outils et de l'identité par utilisateur.

Claude Desktop Chat utilise le serveur local de l'extension `.mcpb`. Le plugin Holo Agency apporte le skill, mais son serveur MCP transmis par dépendance ne s'exécute localement que dans Cowork et Claude Code. Un futur connecteur Compte distant devra être joignable en HTTPS et identifier chaque utilisateur. Ces chemins sont distincts dans la recette d'installation.
