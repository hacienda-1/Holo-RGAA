---
name: agency
description: Relier un compte d'agence et ses constats RGAA au code source, puis préparer une correction vérifiable.
---

# Holo Agency dans Codex

Demande le compte, l'URL, l'identifiant d'audit et les preuves disponibles. Si `RGAA_COMPTE_BASE_URL` et `RGAA_COMPTE_API_KEY` sont configurés, utilise les outils `compte_*` du serveur `rgaa-mcp` pour retrouver le compte. Sinon, utilise le dossier d'audit transmis par l'utilisateur et indique que le portefeuille n'est pas connecté.

Pour le RGAA assisté, suis le skill `audit`. `audit_url` en mode `complet` traite le périmètre des 106 critères et renvoie un résumé. Appelle `analyze` sur les pages échantillonnées pour obtenir les preuves par critère. Pour le RGESN, `a11y.rgesn_audit` exige une capture réseau et ne produit pas de score global. Pour SEO, AEO et GEO, `seo.evaluate` exige un instantané figé, et les contrôles sans données restent `non_evalue`. Présente séparément les limites de chaque audit.

Pour relier un constat au dépôt, utilise `source_map` quand disponible, puis inspecte les appelants et tests du composant avant modification. Suis les skills `remediate` et `verify` pour proposer la correction, obtenir l'accord requis et vérifier le résultat. Retourne un résumé transférable comprenant compte, actif, audit, critères, références de preuves, fichiers modifiés, tests et éléments restant à revoir.

Si la tâche demande d'inspecter une page authentifiée ou de reproduire un défaut dans une interface, utilise le navigateur disponible dans l'hôte après les permissions nécessaires. Dans Codex desktop, `@Chrome` peut utiliser un profil connecté et `@Browser` une session séparée. Le mode développeur peut aider pour le DOM, la console et le réseau après accord explicite. Pour une vérification reproductible, privilégie les tests du dépôt ou Playwright déjà disponible. Consigne l'URL, les étapes et les observations, puis relie-les aux preuves de l'audit Holo. Ne présente pas une simple capture de navigateur comme un verdict RGAA.

Ne déduis pas la conformité d'un test réussi. La décision de revue et l'autorisation d'envoyer un livrable appartiennent aux personnes habilitées. Les empreintes d'opportunité de `compte_brief` ne sont pas encore vérifiées contre un bundle d'audit.
