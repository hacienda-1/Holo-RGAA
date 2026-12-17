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
