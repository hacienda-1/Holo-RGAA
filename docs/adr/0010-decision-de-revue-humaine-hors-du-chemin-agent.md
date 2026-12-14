# ADR 0010 — Décision de revue humaine hors du chemin agent

- **Statut : accepté dans la Wayfinder principale**
- **Date :** 2026-12-11
- **Référence produit :** PRD Holo plateforme v2.3, PRD Europe v3.7, ticket `prd-05`; portes d'implémentation [#572](https://github.com/hacienda-1/Holo-RGAA/issues/572) et [#573](https://github.com/hacienda-1/Holo-RGAA/issues/573).

## Décision

Une décision de revue est un acte humain, jamais une sortie d'agent. Elle est rattachée à un compte personnel et à l'empreinte de la preuve examinée, puis signée avec une clé inaccessible au processus de l'agent. L'application d'un correctif ou l'envoi d'un livrable exige cette décision signée. Un hook `PreToolUse` ajoute une défense en profondeur, mais n'est pas à lui seul une frontière de confiance : les chemins serveur doivent aussi refuser qu'un bearer ou outil agent crée une décision attribuée à un humain.

## Conséquences

- #572 et #573 sont des portes de lancement du pilote M1; l'API actuelle, qui signe une `ReviewDecision` avec une clé serveur à la suite d'une authentification Bearer générique, ne satisfait pas encore cette décision.
- La CI M1 reste limitée au lint statique; toute utilisation de résultats assistés ou toute application de correction attend la revue humaine signée.
- Les tests de sécurité doivent couvrir la route API et le contournement du hook par le shell de l'agent.
