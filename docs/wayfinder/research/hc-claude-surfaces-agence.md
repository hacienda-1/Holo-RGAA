# Surfaces Claude pour Holo Agency

Recherche documentaire du 19 décembre 2026. Sources officielles Anthropic consultées à cette date. Cette note distingue les capacités de l'hôte des fonctions déjà livrées par Holo.

## Répartition des surfaces

| Surface | Capacité établie | Emploi Holo pertinent |
|---|---|---|
| Claude Desktop Chat | Une extension `.mcpb` installe un serveur MCP local visible dans les conversations. Les skills et commandes d'un plugin sont également disponibles dans Chat. Un serveur MCP local référencé *par le plugin* s'exécute dans Cowork et Claude Code, pas dans Chat. | Distribuer `rgaa-mcp` en `.mcpb` pour l'audit local, et le skill Holo Agency séparément si l'on veut des parcours guidés dans Chat. Ne pas supposer que l'installation du plugin Claude Code seule y apporte les outils locaux. [Extensions Desktop](https://support.claude.com/en/articles/10949351-getting-started-with-local-mcp-servers-on-claude-desktop), [plugins](https://support.claude.com/en/articles/13837440-use-plugins-in-claude), [choix connecteur](https://support.claude.com/en/articles/11725091-when-to-use-desktop-and-web-connectors). |
| Claude Cowork | Les plugins chargent skills et commandes, et peuvent exécuter hooks, sous-agents et MCP local. Un navigateur intégré et le contrôle de l'ordinateur sont disponibles selon l'accès du compte. | Préparer briefs, rapports et passages de relais avec les fichiers locaux, puis utiliser le navigateur pour les étapes visibles. [Plugins](https://support.claude.com/en/articles/13837440-use-plugins-in-claude), [computer use](https://support.claude.com/en/articles/14128542-let-claude-use-your-computer-in-cowork). |
| Claude Code | Les plugins peuvent regrouper skills, commandes, hooks, sous-agents et serveurs MCP. L'intégration Chrome permet d'enchaîner code, DOM, console et vérification dans le navigateur. | Reproduire un défaut RGAA, identifier le composant commun, corriger puis vérifier avec les outils `rgaa-mcp` et Chrome. [Architecture des extensions](https://code.claude.com/docs/en/features-overview), [Chrome](https://code.claude.com/docs/en/chrome). |
| Chrome side panel | Le panneau peut voir et agir sur la page. Dans l'expérience Cowork, les plugins, skills et connecteurs du compte y fonctionnent. | Lancer un diagnostic de découverte sur la page courante, préparer un bref pour le compte, puis poursuivre dans Desktop. [Claude in Chrome](https://support.claude.com/en/articles/12012173-get-started-with-claude-in-chrome). |

## Profondeur navigateur et ordinateur

Claude Code avec Chrome peut lire DOM, console et requêtes réseau, utiliser la session connectée du navigateur, réaliser des captures et enregistrer des GIF. Il ouvre des onglets visibles et s'arrête à la connexion ou au CAPTCHA. L'utilisateur doit activer Chrome par `--chrome` ou `/chrome`. Le projet ne peut pas l'activer à sa place. L'intégration exige une connexion Claude directe compatible, et n'est pas disponible avec une simple clé API ou dans WSL. Les navigateurs Chromium compatibles avec Claude Code ne signifient pas que le panneau autonome fonctionne ailleurs que dans Google Chrome. [Documentation Chrome pour Claude Code](https://code.claude.com/docs/en/chrome), [panneau Chrome](https://support.claude.com/en/articles/12012173-get-started-with-claude-in-chrome).

Le contrôle de l'ordinateur est un outil de dernier recours pour une application locale sans connecteur ni API. Dans Claude Code CLI, il s'agit d'un serveur MCP intégré `computer-use`, désactivé au départ, disponible sur macOS 14+ en session interactive avec permissions système et approbation de l'application par session. Dans Desktop Cowork, la disponibilité annoncée couvre macOS et Windows selon l'abonnement et les réglages de l'organisation. [Claude Code computer use](https://code.claude.com/docs/en/computer-use), [Cowork computer use](https://support.claude.com/en/articles/14128542-let-claude-use-your-computer-in-cowork).

Pour Holo, conserver `rgaa-mcp` comme source des constats et de la preuve structurée. Chrome aide à reproduire et observer les interfaces authentifiées. Le contrôle de l'ordinateur sert aux logiciels sans API, par exemple un outil interne de l'agence. Une capture visuelle ou un clic n'établit pas à lui seul une conformité RGAA.

## Connecteurs et distribution

Un connecteur MCP distant est accessible sur les surfaces Claude après configuration du compte. Anthropic initie la connexion depuis son infrastructure, même pour Desktop et Cowork. Le serveur doit donc être exposé en HTTPS sur le port 443 ou passer par un tunnel d'entreprise compatible. Un connecteur distant personnalisé ne transfère pas de fichiers. Des identifiants partagés donnent le même accès à leurs utilisateurs. [Connecteurs MCP distants](https://support.claude.com/en/articles/11175166-get-started-with-custom-connectors-using-remote-mcp).

La séparation Holo recommandée est donc la suivante. Le `.mcpb` local exécute les audits proches du navigateur et du dépôt. Un éventuel connecteur distant Compte sert au portefeuille et au passage de relais entre hôtes, après ajout d'une identité par utilisateur et d'autorisations côté serveur. Le plugin transmet les instructions de persona et de parcours. Il ne remplace ni le serveur local ni le stockage partagé.

Les plugins ajoutés dans Claude Chat ou Desktop se synchronisent avec Claude Code pour les comptes connectés à Claude, sous réserve des conditions de version et d'organisation. La synchronisation ne couvre pas la connexion par clé API ou les fournisseurs tiers. Un plugin local MCP s'exécute en Cowork et Claude Code, tandis que le `.mcpb` garde la voie locale de Chat. [Plugins Claude](https://support.claude.com/en/articles/13837440-use-plugins-in-claude), [choix connecteur](https://support.claude.com/en/articles/11725091-when-to-use-desktop-and-web-connectors).

## Expériences à prototyper

1. Dans Desktop Chat, installer le `.mcpb` et le plugin Holo Agency, puis vérifier que le skill déclenche réellement `rgaa-mcp`.
2. Dans Claude Code, activer Chrome volontairement, auditer une page de démonstration, corriger un composant et vérifier DOM, console et résultat RGAA.
3. Dans le panneau Chrome sur un site de démonstration, utiliser le skill de découverte et mesurer ce qui reste accessible lorsque Desktop est fermé.
4. Dans Cowork, tester le navigateur intégré et le contrôle de l'ordinateur sur un workflow d'agence sans API. Mesurer l'effort d'approbation et les sorties exploitables comme preuve.
5. Pour un connecteur Compte distant, tester l'identité par utilisateur et l'isolation des comptes avant toute distribution interagence.

Les capacités hôtes ci-dessus ont été vérifiées dans la documentation, pas par des essais de Holo sur ces hôtes. Les modalités de déploiement et de disponibilité changent selon le plan et l'organisation.
