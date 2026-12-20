---
name: cartographie
description: Cartographier les actifs déclarés d'un compte client.
---

# Cartographier les actifs du compte

Lire le compte et ses actifs avec les outils Compte, puis demander les audits de domaine pertinents. Pour un actif avec URL, proposer l'audit RGESN et l'évaluation SEO ; ne les lancer qu'avec leurs entrées requises disponibles. Présenter les réponses du moteur sans conclure à la place du relecteur.

## RGESN et SEO

Conserver `compte_id`, l'identité de l'actif et son URL avec chaque résultat. Pour RGESN, appeler `a11y.rgesn_audit` avec une capture réseau JSON de type `NetworkCapture` et, si disponible, la déclaration de l'équipe. Pour SEO, appeler `seo.evaluate` avec un instantané figé conforme au schéma SEO ; si une collecte PSI/CrUX est souhaitée, appeler d'abord `seo.collect_performance` et fusionner ses sections dans l'instantané. Ces outils ne construisent pas eux-mêmes les captures ou instantanés à partir de l'URL : demander l'import ou la collecte de ces entrées quand elles manquent, sans inventer de contenu.

Présenter séparément chaque domaine et ses contrôles `non_evalue`, absents ou en échec. Si une entrée manque, est partielle ou si un outil échoue, conserver toute réponse partielle et afficher l'état comme incomplet/indisponible avec le motif ; ne pas déclarer de score RGESN ou SEO global. Les résultats d'un domaine ne remplacent jamais les résultats d'un autre, et une validation humaine reste distincte d'une collecte automatisée.
