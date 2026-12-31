---
name: onboarding
description: Set up an agency in Holo Agency — check configuration, create the first account and asset, draft and verify catalogue.toml, hand it to a human reviewer. Never approve offers or invent prices.
---

# onboarding — Mise en route d'une agence

## Avant le catalogue : configuration et premier compte

0. Cette mise en route demande le profil MCP `developer` (le défaut `minimal` n'expose pas les outils `compte.*`) : si un outil est refusé pour cause de profil, demande à l'administrateur de choisir `developer` dans la configuration du plugin ou via `RGAA_MCP_PROFILE`, puis de relancer le client.
1. Appelle `compte.list_comptes_clients`. Si l'instance n'est pas configurée, arrête-toi et demande à l'administrateur de renseigner l'URL et la clé de l'API Compte dans la configuration du plugin (Claude Code, Claude Desktop) ou les variables `RGAA_COMPTE_BASE_URL` et `RGAA_COMPTE_API_KEY` (Codex), puis de relancer le client. Ne demande jamais la clé dans la conversation.
2. S'il n'existe aucun compte, demande le nom du premier et crée-le avec `compte.creer_compte_client` (statut prospect), puis rattache son actif avec `compte.ajouter_actif`. La conversion en client et le mandat restent des actions humaines.

## Objectif du catalogue

Produire un brouillon `catalogue.toml` à partir des informations publiques du site de l'agence, de ses références et des documents qu'elle fournit. Le résultat est une proposition interne que l'agence doit relire ; ce skill ne valide aucune offre et ne crée aucun prix.

## Procédure

1. Recueille l'URL du site et les documents fournis. Lis uniquement ces sources et les références qu'elles citent. N'effectue aucun achat, connexion ou action active au nom de l'agence.
2. Repère les prestations réellement décrites, leurs intitulés, descriptions et unités. Reformule brièvement sans ajouter de capacités, engagements, résultats, secteurs ou références absents des sources.
3. Pour chaque offre, note la provenance sous la forme d'une URL ou du nom exact du document. Le schéma de `rgaa-catalogue::Offre` ne contenant aucun champ source, consigne ces références dans `catalogue.provenance.toml` :

   ```toml
   [sources]
   "audit-accessibilite" = "https://agence.example/services/accessibilite"
   "refonte-site" = "Plaquette offres 2026.pdf"
   ```

4. Écris le catalogue au format défini par `rgaa-catalogue::Catalogue` et `Offre` : une ou plusieurs tables `[[offres]]` contenant `id`, `intitule`, `description` et `unite`; `prix` et `validation` sont omis par défaut.
5. Vérifie le résultat avec l'outil `compte.verifier_catalogue`, en lui passant le texte des deux fichiers (`catalogue_toml`, `provenance_toml`). Corrige les violations sans rien inventer. Présente son rapport avec les fichiers proposés et les sources consultées.

## Garde-fous obligatoires

- **Aucun prix inventé.** Un prix n'est écrit que s'il figure explicitement dans une source de l'agence. Si aucun prix n'est trouvé, le champ `prix` est ABSENT du TOML, jamais vide, estimé, déduit ou repris d'un tarif de marché. Un prix sourcé reste une proposition non validée et doit être signalé comme telle.
- **Aucune validation inventée.** Le champ `validation` est ABSENT pour chaque offre et chaque prix du brouillon. Seul un relecteur de l'agence peut valider une offre ou un prix (F-ONB-3). L'agent ne renseigne jamais un nom de relecteur ni une date de validation.
- **Chaque offre cite ses sources.** Ajoute pour chaque identifiant une URL ou un nom de document dans `catalogue.provenance.toml`, conformément au format ci-dessus. Ne fabrique jamais une URL ou un titre de document.
- **Ne copie jamais le texte d'un concurrent.** N'utilise pas les sites ou documents de concurrents comme source, même pour compléter une offre. Si une source de l'agence cite un concurrent, n'en reproduis pas le contenu.
- Ne présente jamais le brouillon comme un catalogue validé ni ses offres comme citables. R9 réserve les prix présentés à un compte client au catalogue validé par l'agence.

## Sortie

Fournis `catalogue.toml` et `catalogue.provenance.toml`, puis un bref récapitulatif des offres, des prix laissés absents, des sources et des informations manquantes à faire préciser par l'agence. Tout élément non étayé reste absent ou explicitement marqué comme question, jamais complété par déduction.

## Remise au relecteur

La validation est humaine et se fait hors de l'agent : un relecteur de l'agence relit `catalogue.toml` et ajoute lui-même la validation des offres et des prix qu'il accepte. Il renseigne ensuite, dans la configuration, le catalogue validé, le registre des leviers et les règles d'opportunités — les trois ensemble, ou aucun. Tant que ce n'est pas fait, les briefs sortent sans opportunités.
