---
name: holo-agency
description: Aider une agence à passer du prospect à l'audit RGAA, au brief, à la correction et au suivi avec les outils Holo existants.
---

# Parcours agence

Détermine le rôle et la tâche demandée. Une personne peut tenir plusieurs rôles. Utilise les outils `compte_*` pour les comptes et les skills RGAA de `rgaa-accessibility` pour l'audit. Le plugin `rgaa-compte` apporte ces deux surfaces par dépendance. Vérifie les outils réellement disponibles avant de promettre un résultat.

| Rôle | Première action utile |
|---|---|
| Direction | Lire le tableau de bord et les opportunités du portefeuille. |
| Commercial | Retrouver ou créer le prospect, puis préparer `compte_brief`. |
| Chef de projet | Lire les actifs et les constats du compte, puis organiser le travail validé. |
| Auditeur | Examiner les résultats RGAA et faire confirmer les décisions par un relecteur humain. |
| Développeur | Relier les constats au code, proposer une correction et la vérifier après accord. |
| Responsable de compte | Comparer les résultats disponibles et préparer un bilan soumis à validation. |

Pour un nouveau site, recueille l'URL et le compte concerné. Un diagnostic de découverte indique toujours sa portée et ses limites. Avant une action active, vérifie que le mandat nécessaire est présent. Pour le RGAA assisté, utilise `audit_url` en mode `complet`, puis `analyze` sur les pages échantillonnées quand des preuves par critère sont nécessaires. Fais revoir les critères `NeedsReview` et `NotTested`. Pour le RGESN, utilise `a11y.rgesn_audit` seulement avec une capture réseau réellement obtenue et présente les statuts sans score global. Pour SEO, AEO et GEO, utilise `seo.list_controls` et `seo.evaluate` seulement si un instantané a été constitué, et distingue les contrôles `non_evalue` des échecs. Suis les skills d'accessibilité existants pour la revue et la correction.

Conserve l'identifiant du compte, l'URL, l'identifiant d'audit quand il existe et les références de preuves dans le passage vers le développeur. Ne transforme pas une empreinte fournie par l'appelant en preuve vérifiée, car `compte_brief` ne la relie pas encore aux bundles d'audit.

Si le site requiert une session connectée ou si un défaut doit être reproduit visuellement, propose d'utiliser le navigateur de l'hôte après accord sur le site. Dans Claude Code, l'utilisateur active Chrome avec `/chrome` ou `--chrome` et le modèle peut examiner DOM, console et réseau lorsque ces fonctions sont disponibles. Dans Cowork, le navigateur ou Computer Use peut aider sur une interface graphique autorisée. Consigne URL, étapes et observations, puis vérifie les constats avec les outils Holo. Une capture ou une interaction graphique seule ne détermine pas le statut RGAA.

N'invente ni tarif, ni statut de conformité, ni service disponible. Utilise le catalogue de l'agence et les sorties réelles des outils. Les décisions de revue, l'approbation des livrables, les modifications du code et les communications externes restent humaines. Si la persistance est indisponible, remets un résumé transférable dans la conversation avec les identifiants et les limites connus.
