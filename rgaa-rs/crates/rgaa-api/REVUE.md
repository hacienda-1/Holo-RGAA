# Connexion personnelle à la revue

Le pilote utilise un seul processus API derrière HTTPS. Le redémarrage invalide toutes les sessions et tous les liens. Pour plusieurs répliques, prévoir un stockage partagé avec consommation atomique des liens.

Configurer sur le processus API uniquement, hors de portée de l’agent et des outils MCP.

- `RGAA_REVIEW_ORIGIN` contient l’origine HTTPS publique exacte, par exemple `https://revue.example.org`, sans barre finale.
- `RGAA_REVIEWERS` contient un tableau JSON de comptes personnels. Chaque adresse et chaque identifiant doivent être uniques. Utiliser l’identifiant réel de l’agence pour `org_id`.
- `RGAA_REVIEW_SIGNING_KEY_<id>` contient le secret personnel de signature associé à cet identifiant de relecteur. Utiliser une clé distincte de toute clé API.
- `RGAA_SMTP_HOST`, `RGAA_SMTP_PORT`, `RGAA_SMTP_USER`, `RGAA_SMTP_PASSWORD` et `RGAA_SMTP_FROM` configurent le relais SMTP avec STARTTLS.

Exemple de structure de la liste de comptes, avec des valeurs fictives.

```json
[{"org_id":"c939a368-e54a-4bd2-988c-637d50c06c80","id":"3214d20a-95d5-4514-929d-53bb6995b84b","email":"alice@example.org"}]
```

Ouvrir `/review`, demander le lien et confirmer son ouverture dans le navigateur. Le lien expire après 15 minutes et ne fonctionne qu’une fois. La session dure une heure au maximum. Une nouvelle connexion ferme la session précédente du même compte. Pour retirer immédiatement un accès, retirer le compte puis redémarrer le service.

Les requêtes de revue avec en-tête Authorization sont refusées, y compris pour les livrables. Les anciennes décisions et leurs signatures sont conservées en base.

## Relire les résultats SEO

Dans la section Revue SEO, charger l’identifiant d’un audit de l’agence enregistré avec la version de chaque contrôle. Les anciens audits sans version restent consultables dans le rapport et demandent une nouvelle collecte avant cette revue. Les preuves incomplètes ne peuvent pas être validées.

Déplier un contrôle et cocher les pages à retenir ou écarter. Le motif est obligatoire pour écarter une non-conformité. Le serveur relit les preuves de l’agence et signe les décisions au nom de la personne connectée. Un lot est enregistré dans une seule transaction PostgreSQL.

La reprise nécessite la même page, le même contrôle, la même version et les mêmes valeurs. Le nom et la date de la décision précédente sont affichés si la signature est encore vérifiable avec les clés configurées de cette agence. Une ancienne signature dont la clé n’est plus disponible reste en base et la décision doit être revue.

## PDF client et approbation distincte

Configurer dans le service de revue, pour chaque agence, les chemins `RGAA_SEO_MISSIONS_<org_id>` (configuration privée de missions) et `RGAA_SEO_BRAND_<org_id>` (marque CabinetBrand). Définir `RGAA_CHROMIUM_BIN` si Chromium ne se nomme pas `chromium`. Le service utilise le moteur PDF de rgaa-report.

Le fichier privé `RGAA_SEO_APPROVAL_KEY_FILE_<id>` est celui du relecteur pour les explications signées et l’approbation du livrable. Fournir le même fichier à la commande d’envoi via `RGAA_APPROVAL_KEY_FILE`. Garder cette clé hors de portée du processus agent. La clé de signature des décisions de page reste distincte.

Depuis l’audit, préparer le PDF. Une non-conformité sans décision bloque la préparation. Les points sans explication signée à jour et les points « à revoir » non relus sont exclus. Le compteur des « à revoir » exclus et l’empreinte sont affichés avant approbation. Sans point publiable, le rapport reste bloqué.

Télécharger et relire le PDF. L’approbation personnelle distincte télécharge le JSON DeliverableApproval. Elle exige le dernier aperçu du compte, valable 15 minutes, et un contenu toujours identique. Aucun fichier fourni par le navigateur ne peut être soumis à signature. Ne pas renommer les fichiers.

La commande suivante effectue la remise locale et consomme l’approbation pour le mois indiqué dans le nom du PDF. L’exemple utilise décembre 2026.

```sh
rgaa deliver --file rapport-seo-2026-12.pdf --approval rapport-seo-2026-12.pdf.json > remise.pdf
```
