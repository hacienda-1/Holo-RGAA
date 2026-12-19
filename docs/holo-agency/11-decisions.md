# Décisions acceptées le 19 décembre 2026

Le cadrage a retenu six personas, un produit Holo Agency accessible sur Claude Desktop, Claude Code et Codex, un compte client comme objet central, une architecture locale et hébergée, des parcours en français, la revue humaine des conclusions et un suivi récurrent comme objectif produit. L'accessibilité RGAA constitue le parcours de référence. RGESN suit après validation de son parcours. DGCCRF et provenance IA restent à évaluer.

Le premier lancement vise des agences partenaires. Les plateformes Desktop visées sont Windows, macOS Intel et macOS Apple Silicon, sous réserve de tests réels. Le modèle économique part des paliers moteur existants et sera fixé après mesure des coûts et entretiens. La recette du scénario complet conditionne une sortie publique.

Décision de produit : `holo-agency` est l'unique plugin actif pour le nouveau parcours agence. Les anciens plugins métier et les plugins d'audit ponctuel sont archivés comme surfaces d'installation autonome; leurs dépôts et capacités moteur restent disponibles pour compatibilité et réutilisation. `rgaa-compte` et `rgaa-accessibility` restent des dépendances internes requises par `holo-agency`, mais ne sont plus des produits cibles séparés. Tout nouveau travail plugin passe par `holo-agency` et ses contrats.

La compatibilité Codex/Desktop est documentée comme intégration au même produit Holo Agency, pas comme une nouvelle gamme de plugins. Les fonctions de portefeuille partagé, d'autorisation individuelle, de dossier blanc et de monitoring ne sont pas présumées livrées par les seules surfaces plugin.
