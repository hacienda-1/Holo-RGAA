# Connecteurs pour comprendre les clients des agences françaises

Cette carte transforme la [recherche sourcée des fournisseurs](../wayfinder/research/holo-agency-connecteurs-france.md) en choix pour Holo. Le compte Holo reste le lien entre client, actif, audit, preuve, décision et références externes. Un connecteur ajoute du contexte ou une action. Il ne change jamais le verdict d'un critère sans mesure et méthode propres au domaine.

## Ensemble utile au lancement

| Contexte nécessaire | Source | Mode dans le plugin | État actuel |
|---|---|---|---|
| Identité du client, mandat, actif et audit | Holo Compte et `rgaa-mcp` | MCP Holo local et API d'instance | Présents, liaison vérifiée opportunité ↔ preuve à terminer. |
| Site et code | Crawl Obscura et dépôt Git, avec GitHub ou GitLab si l'agence y travaille | Local d'abord, connecteur hôte autorisé pour le dépôt distant | Audit et remédiation présents. Le lien compte ↔ dépôt doit être éprouvé. |
| Requêtes, indexation, sitemaps | Google Search Console | API Google en lecture sous consentement client | Catalogue et bibliothèque OAuth présents. Parcours de connexion agence absent. |
| Trafic et pages d'entrée | GA4 ou Matomo selon le client | API en lecture pour les collectes planifiées, connecteur hôte pour la conversation | GA4 est au catalogue. Matomo reste à intégrer. |
| Documents de cadrage et livrables précédents | Drive, SharePoint ou import choisi | Connecteur hôte en lecture ciblée, référence du fichier dans Holo | Aucun raccord automatique au brief. |
| Performance publique | PageSpeed Insights et CrUX | Outils Holo existants avec clé d'agence | Collecte ponctuelle disponible. Comparaison dans le temps à intégrer. |
| DNS public et pile technique | Collecteur de domaine Holo | Lecture publique sans connexion au compte d'hébergement | SPF, DMARC et indices de pile existent. Accès administrateur à la zone inutile pour le premier diagnostic. |

Le contexte public d'un prospect français peut être enrichi par l'[API Recherche d'Entreprises](https://recherche-entreprises.api.gouv.fr/docs/) avec SIREN, SIRET, activité et établissement diffusible. Cette source aide à identifier le bon compte. Elle ne constitue pas une preuve d'audit. L'API est publique avec des limites de débit et ne fournit pas toute la base Sirene.

## Connexions selon les partenaires pilotes

| Besoin | Choix initial | Déclencheur |
|---|---|---|
| Boutique | WooCommerce/WordPress, Shopify ou PrestaShop en lecture seule | Une fiche ou un état inaccessible au crawl public est nécessaire à l'audit. |
| Hébergement et DNS privés | Fournisseur réellement utilisé, par exemple OVHcloud ou Cloudflare | Un contrôle exige une configuration absente de la collecte publique. [Cloudflare](https://developers.cloudflare.com/api/dns/records/methods/list/) permet alors une permission `DNS Read`. |
| Relation commerciale | HubSpot, Pipedrive ou CRM réellement utilisé par l'agence | Le brief doit retrouver propriétaire, étape et rendez-vous. |
| Remédiation | GitHub/GitLab Issues, Jira ou outil utilisé par l'équipe | Un constat validé devient un ticket avec audit et preuve. |
| Campagnes et email | Brevo ou fournisseur du client | Un module délivrabilité est demandé. |
| SEO local | Google Business Profile | Une agence pilote gère des établissements et obtient l'accès API requis. |
| Devis et facturation | Sellsy, Pennylane ou outil choisi | Le flux commercial est validé et l'agence souhaite une écriture contrôlée. |

Les échanges Gmail, Outlook, Slack et Teams peuvent aider une personne à préparer un rendez-vous avec les connecteurs de son hôte. Holo doit enregistrer la référence précise d'un message retenu, et éviter une synchronisation générale de la messagerie. Les API de ces services ne sont pas un prérequis au premier audit.

## Architecture de connexion

1. **Conversation interactive.** Le skill utilise les MCP ou applications que la personne a connectés dans Claude ou Codex. Il vérifie les outils disponibles et demande un fichier choisi si aucun connecteur adapté n'existe. L'accès accordé dans un hôte n'est pas présumé présent dans l'autre.
2. **Collecte récurrente.** Le service Holo appelle l'API officielle du fournisseur avec un consentement lié au compte client. Un MCP hôte interactif ne sert pas de moteur de veille nocturne.
3. **Contexte canonique.** Enregistrer `compte_id`, actif, fournisseur, identifiant externe, autorisation, portée, date, période et provenance pour chaque observation importée. Lier les preuves d'audit à leur bundle et conserver l'état de revue.
4. **Autorisations.** Commencer en lecture seule et limiter les propriétés, fichiers et scopes. Une création de ticket, modification CMS, envoi ou publication demande une autorisation distincte. Déconnecter un client doit arrêter les collectes et révoquer ses jetons.

## Écarts actuels à fermer

Le [catalogue Google](../../rgaa-rs/crates/rgaa-connecteurs/connecteurs.toml) active Search Console, GA4, URL Inspection, PSI et CrUX. La bibliothèque `rgaa-connecteurs` implémente l'autorisation Google avec PKCE, mais `Connecteurs::new` et `demander_consentement` ne sont appelés par aucune route API ou outil MCP de production. Le stockage des jetons est actuellement un fichier local privé dans `~/.rgaa/jetons`, avec permissions 0700/0600, sans chiffrement applicatif dans [MagasinJetons](../../rgaa-rs/crates/rgaa-local-store/src/jetons.rs). Ce modèle doit être revu pour une instance hébergée multi-utilisateur.

Le premier test de bout en bout connecte un client de démonstration à Search Console et à GA4 ou Matomo, importe une période datée, construit l'instantané SEO, puis prouve qu'un second compte ne lit ni jeton ni données du premier. Les plateformes boutique et CRM se choisissent d'après les agences pilotes. La [revue de sortie](14-production-readiness.md) porte les conditions de fermeture.

## Règles de connexion retenues

- Les connecteurs sont opt-in, read-only par défaut et limités à un compte client, un actif, une propriété ou un fichier choisi.
- Chaque observation conserve fournisseur, identifiant externe, portée, période, autorisation, date de collecte et provenance.
- GA4 et Matomo sont des alternatives. Si aucun n'est autorisé, l'absence est explicite et ne produit aucune valeur inventée.
- Les tâches récurrentes sont déclenchées par une commande Holo et un ordonnanceur du système (Task Scheduler, launchd ou systemd); aucun daemon permanent n'est requis au premier lancement.
- La révocation invalide le jeton et arrête les collectes futures. Les données restent soumises à la politique de conservation et de purge de l'agence.
- Le contexte importé doit alimenter un bundle vérifiable; un résumé de conversation est un secours de transfert, jamais la preuve canonique.

La structure du plugin suit les patterns d'outils de référence: une commande `doctor` sans coût, des skills spécialisés en français, des sorties JSON/Markdown/HTML et un contrôle d'intégrité. Les hooks automatiques et les connecteurs d'écriture sont hors du premier lancement.
