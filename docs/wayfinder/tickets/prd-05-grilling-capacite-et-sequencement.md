# Capacité d'exécution : que livre-t-on en M-1, M0, M1, M2 avec 2 développeurs ?

- Label: `wayfinder:grilling` (HITL)
- Status: resolved · Assignee: (unclaimed)
- Blocks: Plan B · Financement · PRD unique
- Blocked by: (none — frontier)

## Question

Cabinets et secteur public n'étant pas gelés, comment séquencer D4 (banc de qualité), D5 (CI optimisée), la page de revue, les `ReviewEvent` signés, la calibration 19→106 et le lint statique du pilote sur 2 développeurs et 0,75 expert ? Qu'est-ce qui sort de M1 ?

## Context

Le v3 omet D4 et D5 des jalons. Décisions déjà prises : pilote = lint statique seul, signature obligatoire des `ReviewEvent`, socle produit = PRD du dépôt. Appeler `grilling` et `domain-modeling`.

Le PRD Europe v3.1 place déjà la page de revue et les décisions opposables en M1, mais listait la signature cryptographique en M2. La Wayfinder principale a renforcé V-6 : toutes les décisions de revue doivent être signées avec une clé inaccessible à l'agent et protégées par un hook `PreToolUse`. Cette exigence rend la revue signée préalable au pilote M1. La cohorte d'évaluation (cabinets) reste distincte du segment de marché prioritaire (agences/ESN e-commerce).

**Référentiel des identifiants :** dans cette question, D4 (« banc de qualité ») et D5 (« CI optimisée ») désignent les éléments du PRD v3.1 de revue et recalage. Le D4 du PRD Europe désigne le pilote `managed` sur instance dédiée ; ne pas employer « D4 » seul dans une résolution.

## État du code qui contraint le séquencement

Vérifié sur `master` @ `430801a9` :

- `rgaa-api/src/review.rs` signe une `ReviewDecision` qui contient un `ReviewEvent`, avec une clé serveur par identifiant de clé API (`RGAA_REVIEW_SIGNING_KEY_<key_id>`). Le type `ReviewEvent` stocké dans les résultats d'audit n'a pas lui-même de champ de signature.
- `/review` et `/review/decisions` sont protégées par l'authentification générique `audit_auth`; le code ne distingue pas une action humaine d'un appel agent. Un bearer autorisé à cette route peut déclencher la signature côté serveur.
- La page de revue est une démonstration avec données factices; son formulaire est explicitement désactivé. Elle n'est donc pas utilisable par un pilote M1.
- Aucun hook `PreToolUse` de revue n'apparaît dans `.claude/settings.json` ni dans `plugins/rgaa-consultant/hooks/hooks.json`. Le hook mentionné dans une skill d'accessibilité concerne les éditions `Edit|Write`, pas la validation de décisions de revue.

Conséquence factuelle : la signature serveur existe, mais le flux de revue humaine défini par la carte (identité humaine, clé hors du chemin d'appel de l'agent et hook de validation) n'est pas encore opérationnel. La capacité nécessaire pour rendre la revue signée utilisable doit donc être explicitement incluse dans M1 ou reportée avec une décision de périmètre.

**Séquencement impliqué :** le lint statique est seul dans la CI M1; la CI optimisée D5 relève de M2. Le banc de qualité D4 (v3.1) est placé en M0. La décision « signature obligatoire » impose le flux humain complet en M1; la signature serveur seule ne satisfait pas cette porte. La charge et la capacité restent à estimer avant de promettre une date.

## Séquence retenue

| Jalon | Sortie retenue | Porte / exclusion |
|---|---|---|
| M-1 | Assainissement et prérequis de sécurité du socle | Pas de démonstration tant que les portes D9/P0 applicables ne passent pas. |
| M0 | Banc de qualité D4; préparer le benchmark comparatif de #06 | Le banc et ses références sont prêts avant le pilote; ce benchmark ne réintroduit pas la calibration abandonnée par D7/F-LLM-9. |
| M1 | Pilote payant avec lint statique en CI **et** revue humaine signée | Pas d'IA dans la CI. La revue doit être fonctionnelle, identifier le relecteur humain, signer la preuve et bloquer toute application sans approbation; portes #572/#573 obligatoires. |
| M2 | CI optimisée D5 avec IA | Après les portes de sécurité M1 et le pilote lint; l'IA reste assistive et les décisions de conformité restent humaines/signées. |

Cette résolution distingue **lint statique seul dans la CI M1** de la page de revue du pilote : M1 conserve les décisions humaines opposables du PRD Europe et applique la règle de la Wayfinder principale qui exige une signature protégée. Le terme « seul » exclut l'IA de la CI, pas la revue humaine. Les fonctions propres à Holo Compte restent hors M1 selon C-1. La calibration 19→106 est retirée, car D7/F-LLM-9 l'a remplacée par des plugins qui mesurent, une revue humaine et un suivi du taux de réouverture; le benchmark comparatif de #06 est un contrôle séparé. Les 2 développeurs et 0,75 expert restent une contrainte annoncée, pas une estimation de charge : avant d'engager une date, découper #572/#573, la revue M1, le banc D4 et l'Action de lint en tâches estimées; si le total dépasse la capacité, réduire les fonctions de Compte ou décaler le lancement, sans supprimer les portes de revue signée.

## Résolution

Résolution : lint statique seul dans la CI M1; la page de revue humaine signée reste incluse dans le pilote M1 conformément à V-6 et aux décisions opposables du PRD Europe. La signature doit être inaccessible à l'agent et contrôlée par le hook `PreToolUse`; #572/#573 sont des portes préalables. D5/CI avec IA passe en M2, après le pilote. La calibration 19→106 est retirée selon D7/F-LLM-9; le benchmark de #06 reste distinct. Aucune date ni capacité ferme n'est annoncée avant estimation des tâches.
