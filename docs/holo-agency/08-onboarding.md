# Accueil par hôte

**Claude Desktop Chat.** Installer l'extension selon [le guide MCPB](../mcpb.md), choisir les dossiers autorisés et le fournisseur, puis renseigner les paramètres Compte si le portefeuille est souhaité. Installer aussi le plugin Holo Agency si les skills sont disponibles pour le compte. Le `.mcpb` fournit le moteur local à Chat, tandis que le plugin fournit le parcours guidé. Demander « Aide-moi comme commercial à préparer ce prospect, avec les outils disponibles » en donnant l'URL.

**Claude Cowork et Claude Code.** Le plugin peut utiliser le moteur local via sa chaîne de dépendances. Dans Claude Code, Chrome doit être activé par l'utilisateur avec `/chrome` ou `--chrome` avant de reproduire un défaut dans une session connectée. Cowork peut utiliser son navigateur et Computer Use selon la plateforme et les permissions. Voir [la recherche Claude](../wayfinder/research/hc-claude-surfaces-agence.md).

**Claude Code.** Installer `holo-agency` depuis le marketplace du dépôt, configurer Compte, puis lancer `/holo-agency:demarrer`.

**Codex.** Installer `rgaa-accessibility-codex`, configurer le même moteur et utiliser le skill `agency` avec le dossier d'audit. Vérifier le compte et les preuves avant de toucher au code.

Dans Codex desktop, une agence peut autoriser `@Chrome` pour une page déjà connectée, `@Browser` pour une session séparée ou Computer Use pour une application graphique. Ces capacités demandent leur propre installation et des permissions explicites. Le CLI et l'extension IDE n'ont pas le navigateur intégré. Voir la [recherche sur les surfaces Codex](../wayfinder/research/holo-agency-codex-browser-plugins.md).

Le premier résultat utile est un diagnostic de portée déclarée, un brief ou une prochaine action. Le délai cible de cinq minutes reste à mesurer sur les plateformes partenaires.
