# Acceptation #433 — export des décisions de revue vers Ara

Recette du volet A sur une instance d'Ara **auto-hébergée** (jamais l'instance publique),
au commit épinglé `ARA_PINNED_COMMIT` = `1b0a2c2c72488bdfb74cbedd6ace81101323aa27`.
Réalisée le 2026-12-25.

## Instance locale

```sh
git init ara && cd ara && git remote add origin https://github.com/DISIC/Ara.git
git fetch --depth 1 origin 1b0a2c2c72488bdfb74cbedd6ace81101323aa27 && git checkout FETCH_HEAD
docker run -d --name ara-pg -e POSTGRES_USER=db-user -e POSTGRES_PASSWORD=db-password \
  -e POSTGRES_DB=confiture-db -p 127.0.0.1:55433:5432 postgres:16-alpine
CYPRESS_INSTALL_BINARY=0 corepack yarn install
cd confiture-rest-api && cp .env.example .env
# .env : DATABASE_URL sur 127.0.0.1:55433, MAILER_USER en adresse e-mail,
# S3_ENDPOINT et S3_VIRTUAL_HOST en https://…, JWT_SECRET non vide.
corepack yarn prisma migrate deploy && corepack yarn prisma generate && corepack yarn build
PORT=55434 node dist/main
```

L'API répond sous `http://127.0.0.1:55434/api` ; seule l'API est nécessaire.

## Audit exporté

Audit rapide (25 critères), deux pages et la page `transverses` :

| Page | Décisions humaines |
|---|---|
| Accueil | 1.1 NC (majeur, quick win), 3.1 C, 4.1 NA, 11.1 C ; 5.3 verdict machine seul |
| Contact | 1.1 C, 3.1 C, 4.1 NA, 11.1 NA |
| transverses | 8.3 C, 12.8 NC (majeur, quick win) |

```sh
rgaa-cli export ara audit.json --instance http://127.0.0.1:55434/api \
  --procedure "Recette 433" --auditor-name Relecteur --auditor-email relecteur@example.test
```

## Résultat

Relu par `GET /api/audits/:editUniqueId/results` et `GET /api/reports/:consultUniqueId` :

- Les dix décisions sont sur la bonne page, dont 8.3 et 12.8 sur « Éléments transverses »,
  avec leur commentaire, `userImpact = MAJOR` et `quickWin = true` pour les non-conformités.
- Le verdict machine 5.3 reste `NOT_TESTED`, comme les 64 autres résultats sans décision
  (75 résultats = 3 pages × 25 critères).
- Ara calcule `accessibilityRate = 60`. Notre `verified_compliance_percent` vaut 60 %
  (3 conformes sur 5 applicables). Test de non-régression :
  `rgaa-report` `ara::tests::acceptance_audit_rate_matches_the_rate_ara_computed`.

## Écart trouvé et corrigé

Lors d'un premier essai, les décisions n'avaient pas de preuve (`kind:hash`). Ara les comptait
(taux 60), mais notre rapport non (taux 0), car `verified_status_for` exige une preuve.
Décision du coordinateur : `export ara` n'envoie que les décisions que le rapport compte ; les
autres restent `NOT_TESTED`. La règle de preuve du rapport et la grille CSV (#434) ne changent
pas. Les décisions du tableau ci-dessus portent chacune une preuve.

Contre-essai avec le binaire corrigé : la même décision 3.1 (Accueil), sans preuve, n'est plus
exportée et reste `NOT_TESTED`.

## Limite connue : audit relu en partie

Les taux ne sont égaux que si chaque critère décidé l'est sur toutes les pages. Dans le
contre-essai, 3.1 est conforme sur Contact et non testé sur Accueil. Ara ignore la page non
testée et compte 3.1 conforme (taux 60). Notre rapport exige une décision sur chaque page, ne
compte pas 3.1 et donne 50 %. Ara considère un tel audit comme incomplet
(`isAuditComplete`), et son taux reste donc provisoire jusqu'à la fin de la revue. La règle
du rapport ne change pas.

Vérifié dans l'API seulement ; l'interface web d'Ara n'a pas été lancée. Elle lit ces mêmes
endpoints.

## Reste

Volet B (prise de contact avec l'équipe d'Ara, import JSON en amont) : démarche humaine.
