# Surveillance des sources

Le champ facultatif `source_phrase` des leviers porte la citation exacte. Il est présenté dans le diff de la proposition avant signature. Les anciens registres restent lisibles. Une phrase manquante est signalée pendant la vérification.

- `rgaa seo verifier-sources --registre leviers.toml` vérifie les leviers de l’instance et les textes explicatifs embarqués. Une URL est téléchargée une seule fois par passage, via le résolveur public du Spider, avec une limite de 2 Mio. La comparaison du texte HTML visible normalise les espaces et les caractères Unicode. Une page indisponible, un encodage autre que UTF-8 ou une phrase introuvable produit une alerte à examiner.
- `rgaa seo verifier-sources --echeances` ne fait aucun appel réseau. Elle signale les revues expirées et celles qui arrivent à échéance dans les 30 jours. Sans option de registre, la variable RGAA_COMPTE_LEVIERS puis le registre embarqué sont utilisés.

Ces commandes ne modifient aucun texte ni aucune signature. Un code de retour 1 indique des alertes. Les exemples systemd dans deploy prévoient un contrôle mensuel et un rappel quotidien dans le journal. Adapter le chemin du binaire et le fichier de configuration de l’agence, puis raccorder ces alertes à la supervision du relecteur. Les unités ne sont pas activées par défaut.
