# Holo Prospection

Plugin Claude pour le classeur Holo de recrutement A et B. La commande `/holo-prospection:campagne` coordonne les outils disponibles dans Claude. Le script local lit les fiches, prépare les textes et consigne les événements dans le classeur. Il ne possède ni identifiants, ni accès direct à la messagerie, ni moteur de contrôle d’écran.

## Six outils MCP locaux

Le serveur stdio utilise uv et Python 3.10 ou ultérieur. Il fournit quatre outils de lecture (bilan, liste, fiche, preparer) et deux outils de suivi (consigner, enregistrer_rdv). Les dépendances Python sont téléchargées par uv au premier démarrage. Aucune clé API nécessaire pour ces six outils.

Placer prospects.xlsx dans le dossier du projet ou conserver son emplacement dans le dépôt. Pour désigner une autre copie, définir HOLO_PROSPECTS avec son chemin absolu avant de lancer Claude. Un seul classeur par serveur. Les deux outils de suivi écrivent uniquement dans ce classeur. La commande de campagne reste utilisable avec le script local ou en lecture seule dans un hôte qui ne démarre pas les serveurs MCP locaux.

## Démarrage

Dans Claude Desktop, importer l’archive du plugin dans la section Plugins de Personnaliser, puis partager le dossier de travail contenant `prospects.xlsx` avec Cowork. Autoriser uniquement les applications nécessaires. Pour le contrôle d’écran, activer Computer Use dans les réglages de Claude sur une machine compatible. Consulter les guides [plugins](https://support.claude.com/en/articles/13837440-use-plugins-in-claude) et [Computer Use](https://support.claude.com/en/articles/14128542-let-claude-use-your-computer-in-cowork).

Pour Claude Code, depuis la racine du dépôt, lancer une session locale avec le plugin.

```sh
claude --plugin-dir ./rgaa-rs/plugins/holo-prospection
```

En ligne de commande, le [contrôle d’écran natif](https://code.claude.com/docs/en/computer-use) demande macOS 14 ou ultérieur et une session interactive. Sur Linux, utiliser les connecteurs disponibles, les fichiers et les brouillons locaux.

## Première session

Partager le classeur séparément. Les sources du dépôt se trouvent dans `docs/wayfinder/decouverte-agences/`. Le fichier requis est `prospects.xlsx` avec les feuilles Invitations, Bilan et Messages. Dupliquer le modèle recrutement.xlsx du kit de découverte, puis renseigner les feuilles Invitations et Messages. Conserver les coordonnées clients hors du dépôt.

```text
/holo-prospection:campagne bilan
/holo-prospection:campagne Prépare les brouillons du lot 1 dans la conversation, sans envoi.
/holo-prospection:campagne Vérifie les réponses du lot 1 et présente les relances à valider.
/holo-prospection:campagne Prépare deux créneaux de 40 minutes pour AG002.
/holo-prospection:campagne Prépare le compte rendu de l’entretien AG002 à partir de mes notes.
```

Les actions dans les applications nécessitent un connecteur ou Computer Use autorisé. Le plugin ne lance pas de tâche périodique. Il demande une validation explicite avant les envois et les invitations. Cette consigne guide Claude et ne verrouille pas les boutons des applications. Superviser les opérations. Pour ne permettre aucun envoi, travailler hors messagerie avec le seul classeur.

## Utilisation locale sans Claude

Lancer depuis la racine du dépôt avec uv, ou utiliser Python 3.10+ avec openpyxl 3.1.5 installé. Le premier lancement avec uv peut télécharger la dépendance.

```sh
outil=rgaa-rs/plugins/holo-prospection/skills/campagne/campagne.py
fichier=docs/wayfinder/decouverte-agences/prospects.xlsx
uv run "$outil" "$fichier" bilan
uv run "$outil" "$fichier" preparer --lot 1
uv run "$outil" "$fichier" fiche AG002
uv run "$outil" "$fichier" preparer --lot 1 --message relance
uv run "$outil" --help
```

Les événements avec `--confirmer` mettent à jour le fichier. Travailler sans édition simultanée. Une sauvegarde locale `prospects.xlsx.bak` est remplacée à chaque écriture. Les jours ouvrés excluent les week-ends. Fournir chaque jour férié applicable avec `--ferie AAAA-MM-JJ`. Les relances utilisent les faits enregistrés. Toujours vérifier la boîte de réception avant de contacter une agence.

Les tests créent un classeur fictif temporaire. Ils fonctionnent sans fichier client et sans connexion à Claude.

```sh
uv run --with openpyxl==3.1.5 python rgaa-rs/plugins/holo-prospection/tests/test_campagne.py
uv run --with mcp==1.30.0 --with openpyxl==3.1.5 python rgaa-rs/plugins/holo-prospection/tests/test_serveur.py
```
