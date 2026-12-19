# Connecteurs pour Holo Agency en France

Recherche du 19 décembre 2026. Sources primaires des éditeurs consultées ce jour. Ce document complète la [recherche antérieure sur les connecteurs](hc-05-connecteurs.md) et distingue les fonctions Holo déjà présentes des intégrations à réaliser. Un serveur MCP tiers n'est retenu comme « officiel » que lorsque l'éditeur le publie ou le documente lui-même.

## Décision d'architecture

Le compte client Holo garde les identifiants d'actifs, audits, preuves, décisions et références des systèmes externes. Le serveur `rgaa-mcp` reste la source des contrôles RGAA, RGESN et SEO. Pour une conversation interactive, le plugin peut employer les connecteurs de l'hôte déjà autorisés par chaque utilisateur. Pour un suivi planifié sans utilisateur présent, le service Holo appelle les API officielles avec un consentement par compte client. Les MCP interactifs des éditeurs ne remplacent pas ce second chemin.

La [documentation ChatGPT](https://learn.chatgpt.com/docs/plugins) distingue les skills et les MCP connectés. Un connecteur MCP Holo distant qui expose des données clients et des actions doit authentifier chaque utilisateur et vérifier ses droits au serveur, selon la [documentation OpenAI](https://developers.openai.com/plugins/build/auth). Un [connecteur Claude distant](https://support.claude.com/en/articles/11175166-get-started-with-custom-connectors-using-remote-mcp) part du cloud Anthropic, exige HTTPS sur le port 443 et ne transfère pas de fichiers. La capture locale et les fichiers du dépôt restent donc sur le chemin local.

## Ce que le dépôt possède déjà

Le catalogue `rgaa-rs/crates/rgaa-connecteurs/connecteurs.toml` active Search Console, GA4, URL Inspection, PageSpeed Insights et CrUX. Il laisse `crm-generique` désactivé. `rgaa-connecteurs/src/oauth.rs` gère le consentement et la révocation Google. `rgaa-seo` sait convertir des réponses GSC et GA4 en sections d'instantané. Les sources et limites d'origine sont dans [hc-05-connecteurs.md](hc-05-connecteurs.md) et `rgaa-rs/docs/seo/README.md`. Ces briques ne constituent pas encore un raccordement automatique de chaque compte, actif et passage d'audit dans le plugin agence.

## Ensemble minimal pour le premier parcours agence

| Source | Contexte utile | Voie recommandée | État Holo et condition d'entrée |
|---|---|---|---|
| Holo Compte et audits | Client, actifs, mandat, décisions, preuves, historique | MCP Holo local et API Compte | Existant, liaison vérifiée audit → opportunité encore manquante. |
| Site public et dépôt | Pages, DOM, réseau, code et tests | Obscura et dépôt autorisé, puis GitHub ou GitLab seulement si nécessaire | Audit existant. Une app GitHub de longue durée est préférable à un jeton personnel large selon les [docs GitHub](https://docs.github.com/en/authentication/keeping-your-account-and-data-secure/managing-your-personal-access-tokens). [GitLab](https://docs.gitlab.com/security/tokens/access_token_scopes/) distingue `read_api` de `api`. |
| Search Console | Requêtes, clics, indexation et sitemaps du client | API officielle, OAuth `webmasters.readonly` par propriété | Catalogue et OAuth présents. L'[API](https://developers.google.com/webmaster-tools/v1/api_reference_index) et son [autorisation](https://developers.google.com/webmaster-tools/v1/how-tos/authorizing) sont documentées par Google. Tester le parcours complet de consentement et d'association à l'actif. |
| GA4 ou Matomo | Trafic, pages d'entrée et conversions utiles au diagnostic | GA4 Data API avec `analytics.readonly`, ou API Matomo sur les clients qui l'utilisent | GA4 partiel dans le dépôt. [GA4](https://developers.google.com/analytics/devguides/reporting/data/v1) expose les rapports. [Matomo](https://developer.matomo.org/guides/reporting-api) offre une Reporting API. Son `token_auth` peut avoir tous les droits de l'utilisateur selon [sa documentation](https://developer.matomo.org/guides/authentication-in-depth), donc employer un compte dédié limité et ne jamais mettre le jeton dans l'URL. |
| Dossier client | Mandat, contrat, objectifs, livrables précédents | Fichiers choisis par l'utilisateur via Drive ou SharePoint, ou import explicite | À intégrer au brief Holo avec référence, date et provenance. Google recommande le scope `drive.file` avec sélection de fichier dans ses [docs Drive](https://developers.google.com/workspace/drive/api/guides/api-specific-auth). Microsoft Graph documente `Files.Read` délégué pour [lister un dossier](https://learn.microsoft.com/en-us/graph/api/driveitem-list-children?view=graph-rest-1.0). |

La première sortie peut fonctionner sans GA4, Matomo ni dossier connecté. Le rapport indique alors quels éléments manquent. Chaque connexion appartient à un compte client et à une personne ou un service autorisé, jamais à une clé globale partagée entre agences.

## Connecteurs conditionnels selon l'agence et le client

| Famille | Cas d'usage | Décision |
|---|---|---|
| WooCommerce et WordPress | Inventaire des produits et contenus non publics pour le dossier e-commerce | Ajouter après le parcours web public. Les [clés WooCommerce](https://developer.woocommerce.com/docs/apis/rest-api/authentication/) peuvent être limitées à la lecture. Les [mots de passe d'application WordPress](https://developer.wordpress.org/rest-api/using-the-rest-api/authentication/) sont révocables. Ne pas demander accès aux commandes ou données clients pour un audit des pages publiques. |
| Shopify | Inventaire des produits, collections et thèmes client | Après choix des boutiques pilotes. La [GraphQL Admin API](https://shopify.dev/docs/api/usage/access-scopes) impose des scopes par ressource. Demander uniquement les scopes de lecture nécessaires. |
| PrestaShop | Inventaire et contrôle des boutiques françaises | Après WooCommerce et Shopify ou si les partenaires pilotes l'utilisent. La [Webservice API](https://devdocs.prestashop-project.org/8/webservice/getting-started/) exige une clé et permet de régler les droits par ressource selon [la documentation officielle](https://devdocs.prestashop-project.org/8/webservice/tutorials/creating-access/). |
| CRM de l'agence | Prospect, propriétaire du compte, étape commerciale, prochaine réunion | Choisir avec les partenaires. HubSpot a un [MCP officiel](https://developers.hubspot.com/ai-tools/mcp) pour la session interactive, mais la veille sans utilisateur demande son API. Pipedrive expose [OAuth](https://developers.pipedrive.com/docs/api/v1/Oauth). Le dépôt garde `crm-generique` désactivé. |
| Gestion du travail | Tickets de remédiation, responsables et échéances | Utiliser l'outil réellement employé par l'agence. [GitLab Issues](https://docs.gitlab.com/api/issues/) et [Jira](https://developer.atlassian.com/cloud/jira/platform/scopes-for-oauth-2-3lo-and-forge-apps/) offrent des API. Créer un ticket seulement après revue et avec son identifiant d'audit et ses preuves. |
| Email et campagnes | Briefs reçus, performance de campagnes, délivrabilité | Ajouter par client demandeur. [Brevo](https://developers.brevo.com/docs/how-it-works) fournit une API. Ses [scopes OAuth](https://developers.brevo.com/docs/oauth-scopes) distinguent la lecture des campagnes. L'accès à tout Gmail exige des [scopes restreints](https://developers.google.com/workspace/gmail/api/auth/scopes). Préférer une sélection explicite de messages au lancement. |
| Microsoft 365, Slack et Teams | Notes de projet, échanges et livrables de l'agence | Connecteurs hôte en lecture ciblée si le client les autorise. [Microsoft Graph](https://learn.microsoft.com/en-us/graph/api/driveitem-list-children?view=graph-rest-1.0) peut lire les fichiers. Ne pas synchroniser les conversations entières par défaut. |
| Référentiel SIRENE | Identifier une entreprise française par SIREN ou SIRET et éviter les doublons | Donnée publique de contexte commercial, jamais preuve d'audit. L'[Insee](https://www.insee.fr/fr/information/3591226) fournit l'API Sirene et l'Annuaire des Entreprises. Ne pas utiliser les données protégées d'API Entreprise pour une simple prospection. |
| Google Business Profile | SEO local d'un établissement | Plus tard. L'[API exige une approbation du projet](https://developers.google.com/my-business/content/prereqs) et un OAuth de gestion du profil selon [Google](https://developers.google.com/my-business/content/basic-setup). |
| Pennylane ou Sellsy | Devis, facturation et état commercial | Plus tard, après choix du système de l'agence. [Pennylane](https://pennylane.readme.io/docs/getting-started) distingue token d'entreprise et OAuth partenaire. Le coût d'intégration dépasse le besoin du premier audit. |

## Contrat de données et permissions à construire

1. Enregistrer pour chaque connexion `compte_id`, fournisseur, actif ou propriété externe, identité qui consent, scopes, état, date de dernière collecte et référence de révocation. Ne jamais copier de jeton dans un skill, un prompt ou un rapport.
2. Séparer les outils de lecture, de préparation et d'écriture. Les connecteurs hôte servent la conversation de l'utilisateur. Les appels planifiés utilisent les jetons stockés et les API officielles. Toute création de ticket, modification CMS, envoi ou publication reste une action explicitement autorisée.
3. Lier chaque valeur importée à sa source, sa période, sa date de collecte et son compte. Une donnée CRM ou SIRENE éclaire le contexte, sans devenir une preuve de conformité RGAA, RGESN ou SEO.
4. Permettre de déconnecter un client, révoquer les jetons et arrêter les collectes. Tester qu'un utilisateur ou une agence ne voit jamais les données d'un autre compte.
5. Avant chaque intégration, vérifier dans l'hôte les outils réellement disponibles. Les catalogues de plugins changent. Une API officielle ne signifie pas qu'un MCP officiel existe.

## Ordre de réalisation proposé

Terminer d'abord Holo Compte ↔ audit et le parcours Google déjà codé. Ajouter ensuite un dossier client choisi dans Drive ou SharePoint, puis Matomo comme alternative française à GA4. Brancher un CMS en lecture seule sur les boutiques pilotes. Choisir un CRM et un outil de tickets à partir des usages réels des premières agences. Garder email, comptabilité et Google Business Profile hors du premier périmètre tant qu'un entretien ne montre pas leur nécessité.

Les risques principaux sont la vérification OAuth Google, les permissions trop larges des systèmes clients, la garde des jetons et l'absence actuelle de liaison fiable entre preuves et comptes. Les références citées établissent les surfaces API. Aucun compte fournisseur n'a été connecté ni testé pendant cette recherche.
