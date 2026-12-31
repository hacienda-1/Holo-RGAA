# Holo Agency pour Claude Desktop

Le paquet contient `rgaa-mcp` et les deux exécutables Obscura (`obscura` et `obscura-worker`). Les archives de modèles locaux ne sont pas incluses. Seuls le manifeste et ces trois exécutables sont autorisés dans le paquet.

## Construire

Télécharger dans un même dossier les archives et sommes SHA-256 de la release `rgaa-rs-<version>-<cible>`, ainsi que les archives Obscura 0.2.4 suivantes :

| Cible | Archive Obscura |
| --- | --- |
| `x86_64-unknown-linux-gnu` | `obscura-x86_64-linux.tar.gz` |
| `x86_64-apple-darwin` | `obscura-x86_64-macos.tar.gz` |
| `aarch64-apple-darwin` | `obscura-aarch64-macos.tar.gz` |
| `x86_64-pc-windows-msvc` | `obscura-x86_64-windows.zip` |

Le script vérifie les sommes des archives RGAA et le SHA-256 épinglé d’Obscura dans `install.sh` / `install.ps1`, puis écrit un `.mcpb` déterministe par cible. Le mode à blanc n’a besoin ni des archives ni du réseau :

```sh
scripts/test-pack-mcpb.sh
python3 scripts/pack-mcpb.py --dry-run --version latest
python3 scripts/pack-mcpb.py --version latest --release-dir ./dist --output-dir ./dist/mcpb
```

Les releases publient `holo-agency-<version>-<cible>.mcpb` et la somme
`<paquet>.mcpb.sha256` pour Linux x86_64, macOS Intel, macOS Apple Silicon et
Windows x86_64. Le paquet embarque `rgaa-mcp` et Obscura ; sa version est celle
du crate `rgaa-mcp`, et une release échoue si le tag diverge. Vérifier la somme
avant l'import avec `sha256sum -c <paquet>.mcpb.sha256` (ou `shasum -a 256` sur macOS).

Le manifeste suit le schéma MCPB 0.1 publié par le projet MCPB. Aucun modèle local ni secret n’est versionné.

Le manifeste propose aussi `compte_base_url` et `compte_api_key` facultatifs pour activer le portefeuille Compte de l'agence ; renseigner une URL HTTP(S) et une clé d'API de portée `compte:write`. Ces paramètres sont distincts de `base_url` et `api_key`, qui restent ceux du fournisseur LLM.

## Installer

Ouvrir le `.mcpb` correspondant à la plateforme dans Claude Desktop, choisir explicitement le répertoire des sources et celui de sortie, puis choisir le fournisseur LLM. Le fournisseur local `ollama` est présélectionné ; renseigner un modèle, et une URL pour `custom`. La clé est sensible et reste vide pour les fournisseurs locaux. Réinstaller manuellement le paquet pour une mise à jour. Le plugin Claude Code et `install.sh` restent les replis pour les clients qui n’acceptent pas les extensions.

## Limites connues

`path_guard` rejette les chemins source sortant des racines autorisées ; les fichiers source doivent être réguliers, faire au plus 2 Mio et avoir un type pris en charge. Pour les captures, l’extension ouvre la racine de sortie et écrit relativement à ce descripteur : un remplacement ultérieur d’un sous-dossier par un lien symbolique ne redirige pas l’écriture hors de cette racine. Les destinations symboliques et les fichiers à liens multiples sont refusés.

La lecture des fichiers source reste une validation suivie d’un accès par nom : un processus local du même utilisateur système peut encore remplacer un composant entre ces opérations. Les protections limitent les chemins au moment du contrôle, mais ne rendent pas la lecture atomique. Suivi : [issue #603](https://github.com/jamon8888/Holo-RGAA/issues/603), signalée avec la [PR #597](https://github.com/jamon8888/Holo-RGAA/pull/597).

## Vérifier et administrer l’installation

Dans les paramètres Extensions de Claude Desktop, importer le fichier local et activer Holo Agency. Aucun runtime ni changement de `claude_desktop_config.json` n’est nécessaire pour démarrer le serveur. Vérifier la présence des outils puis demander « Utilise Holo Agency pour rechercher le critère 1.1 » et vérifier le résultat de `catalog.search`. Pour tester l’import de sources, essayer un fichier pris en charge dans le dossier choisi puis un fichier hors dossier, qui doit être refusé. Une pièce jointe au chat ne vaut pas autorisation de lecture. L’import des pièces du dossier d’audit passe par l’outil `compte.importer_piece` (profil `developer`) : le fichier doit se trouver dans le dossier choisi, il est conservé avec son empreinte, sans jamais compter comme vérifié ; le suivi complet reste [#564](https://github.com/hacienda-1/Holo-RGAA/issues/564).

- Avec Ollama sur la machine, les évaluations du serveur nécessitent un modèle installé séparément et restent sur cette instance. Avec un fournisseur distant ou une URL personnalisée distante, le service choisi reçoit les requêtes d’évaluation, qui peuvent contenir du texte, du code et des captures. Vérifier la destination avant un audit client.
- Claude reçoit les messages et résultats d’outils transmis dans la conversation, même avec Ollama. Les audits web contactent les sites ciblés. Les opérations Compte configurées contactent l’instance indiquée pour lire ou modifier le portefeuille.
- En cas d’échec, consulter `mcp.log` et `mcp-server-<nom>.log` dans `~/Library/Logs/Claude` sur macOS ou `%LOCALAPPDATA%\Claude\logs` sur Windows. Masquer les secrets et données client avant partage.
- Pour une mise à jour privée, vérifier la somme du nouveau paquet, le réinstaller et contrôler les dossiers et les outils. Pour désinstaller, supprimer Holo Agency dans Extensions. Gérer les fichiers exportés séparément.
- En Enterprise, faire vérifier par l’administrateur les règles du poste, prioritaires sur les listes d’autorisation et de blocage de l’organisation. Si les extensions privées sont bloquées, utiliser uniquement un [mode manuel autorisé](rgaa-plugin-install.md). La distribution directe ne publie rien dans l’annuaire Anthropic. Les commandes et skills Claude Code restent séparés.

Voir le [guide Anthropic des serveurs locaux](https://support.claude.com/en/articles/10949351-getting-started-with-local-mcp-servers-on-claude-desktop).

## Recette de release

La CI exécute `mcpb pack` sur chaque contenu extrait et conserve le ZIP déterministe pour la publication. Sur chaque cible, `python3 scripts/smoke-mcpb.py chemin/paquet.mcpb` installe le contenu dans un dossier temporaire et vérifie le démarrage et la liste des outils. Utiliser uniquement un paquet de confiance, car ce test exécute le binaire.

Pour chaque version, consigner la version de Desktop, le système, l’architecture et le résultat du parcours ci-dessus sur Windows x64 et les deux architectures macOS. Le test stdio ne valide pas l’interface Desktop. Le support de Desktop sur Linux reste à confirmer. Les paquets ne sont pas signés.
