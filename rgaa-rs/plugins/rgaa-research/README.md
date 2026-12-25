# Plugin Auto Research

Plugin agent autonome pour proposer un plan Auto Research. Il orchestre le moteur `rgaa-mcp` et active le groupe `research` ; il ne dépend pas du plugin Compte.

Le groupe et ses outils suivent la licence `Feature::Research`, réservée aux paliers Professional et Team : jamais au palier gratuit.

Installation : `/plugin install rgaa-research --marketplace jamon8888/Holo-RGAA`.

Outil exposé : `compte_proposer_recherche`. La skill présente le plan et l'estimation de coût renvoyés par le moteur. Elle ne calcule aucun prix, n'approuve aucun plan et ne pose aucune décision : la validation reste humaine, hors MCP.
