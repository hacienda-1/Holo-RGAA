---
description: Évaluer RGESN et SEO pour un actif client à partir des entrées disponibles.
---

Pour le `compte_id` et l'actif indiqués, confirmer que l'actif appartient au compte et conserver son URL dans le compte rendu. Appeler `a11y.rgesn_audit` si une capture réseau `NetworkCapture` est fournie et `seo.evaluate` si un instantané SEO figé est fourni. Pour PSI/CrUX, utiliser `seo.collect_performance` sur l'URL publique puis fusionner les sections retournées dans l'instantané avant l'évaluation.

Pour chaque domaine, afficher `complet` seulement si l'entrée attendue a été évaluée, `partiel` si une entrée ou des contrôles manquent, et `indisponible` si la collecte ou l'outil échoue. Si une entrée manque, demander son import ou sa collecte. Les outils actuels n'extraient pas la capture RGESN ni l'instantané SEO depuis une URL seule : ne pas fabriquer ces données. Présenter les statuts disponibles, les contrôles `non_evalue`, les échecs et les raisons d'indisponibilité séparément pour chaque domaine ; garder les réponses partielles. Ne jamais produire un score global RGESN ou SEO à partir de contrôles incomplets.
