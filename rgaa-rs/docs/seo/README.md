# Domaine SEO, AEO, GEO et données structurées

Les contrôles vivent dans la crate `rgaa-seo`. Le référentiel est `crates/rgaa-seo/controles.toml` (v1, 165 contrôles, IDs stables) :

- `moteur = "seo"` : 138 contrôles évalués par `rgaa-seo` ;
- `moteur = "existant"` : 17 contrôles déjà produites ailleurs (domaine `seo` de l'orchestrateur, `rgaa-research`, `rgaa-audit-traceurs`) ;
- `moteur = "rgaa"` : 10 contrôles portés par le moteur RGAA, croisées sans double comptage.

Le test `crates/rgaa-seo/tests/couverture.rs` échoue si un contrôle du moteur `seo` n'est jamais émis sur l'instantané de référence. Il échoue aussi si un contrôle est émis hors du référentiel.

## Ce qui rend un contrôle déterministe

- Les contrôles sont des fonctions pures d'un **instantané** figé. Le rapport porte le SHA-256 de cet instantané : deux rapports au même hash sont identiques.
- Toutes les dates partent de `instantane.date`. Aucune ne vient de l'horloge.
- Il y a six verdicts : `conforme`, `non_conforme`, `a_revoir`, `rien_a_signaler`, `non_evalue`, `non_applicable`. Il n'y a **aucun score agrégé**, seulement des comptes par famille.
- Le verdict dépend de la **nature** du contrôle, fixée par sa source publiée :

  | Nature | Respecté | Non respecté |
  |---|---|---|
  | `exigence` : la source impose, ou dit que le contenu sera ignoré, bloqué ou non éligible | `conforme` | `non_conforme` |
  | `recommandation` : la source conseille | `conforme` | `a_revoir` |
  | `repere` : aucune source, ou une source qui ne fonde pas le seuil | `rien_a_signaler` | `a_revoir` |

  Seule une exigence peut rendre `non_conforme`. Un repère ne rend jamais `conforme`.
- Un contrôle qui n'a rien pu mesurer rend `non_evalue`, jamais `a_revoir` : donnée absente de l'instantané (pas de Search Console, pas de `robots.txt`…), audit sans score, capture sans en-têtes. `non_evalue` ne vaut jamais conformité.
- Les seuils éditoriaux des repères sont réglables dans `seuils`.
- Les requêtes Search Console ne sortent qu'en empreinte `sha256:…`.
- Aucun LLM n'intervient dans un verdict.

## Surfaces

| Surface | Ce qu'elle fait | Réseau |
|---|---|---|
| Audit (`domains: ["seo"]`) | Évalue les pages déjà capturées par le spider ; une `DomainObservation` par contrôle et par sujet, `source = "controles-seo:<ID>"` | aucun appel en plus |
| MCP `seo.list_controls` | Référentiel des contrôles (libre) | non |
| MCP `seo.evaluate` | Rapport complet d'un instantané (licence `Research`) | non |
| MCP `seo.collect_performance` | Sections `psi`, `crux`, `crux_absents` pour une URL (licence `Research`) | PSI + CrUX |
| `rgaa seo controles` | Référentiel, filtrable par `--famille` | non |
| `rgaa seo evaluer <fichier>` | Rapport texte ou `--json` ; code de sortie 1 s'il y a un `non_conforme` | non |
| `rgaa seo score-ia --audit <résultat.json> --observations <fichier.csv\|json> [--marque] [--json]` | Score AEO/GEO du site (voir plus bas) | non |
| `rgaa seo collecter-perf <url>` | Comme `seo.collect_performance` | PSI + CrUX |
| `rgaa seo cle definir` / `etat` | Range la clé d'API (trousseau ; sous Linux `~/.rgaa/google_api_key` en 0600) / dit où elle est trouvée | non |
| `rgaa seo verifier [--url]` | Diagnostic d'onboarding | PSI + CrUX avec `--url` |

## Format de l'instantané

Seuls `date` et `site` sont obligatoires. Chaque section absente rend `non_evalue` pour les contrôles qui la lisent ; elle ne produit pas d'échec.

```json
{
  "date": "2026-12-10",
  "site": "https://ex.fr/",
  "pages": [{
    "url": "https://ex.fr/", "statut": 200, "html": "<!DOCTYPE html>…", "html_tronque": false,
    "rendu": "<html>… DOM après JavaScript …</html>",
    "en_tetes": { "content-type": "text/html; charset=utf-8", "x-robots-tag": "…" },
    "redirections": [{ "url": "http://ex.fr/", "statut": 301 }, { "url": "https://ex.fr/", "statut": 200 }],
    "ressources": [{ "url": "https://ex.fr/a.png", "octets": 120000, "type_mime": "image/png" }],
    "profondeur": 0
  }],
  "robots_txt": { "url": "https://ex.fr/robots.txt", "statut": 200, "contenu": "…" },
  "sitemaps": [{ "url": "https://ex.fr/sitemap.xml", "statut": 200, "contenu": "<urlset>…" }],
  "llms_txt": { "url": "https://ex.fr/llms.txt", "statut": 200, "contenu": "…" },
  "indexnow": null,
  "variantes": [{ "depart": "http://ex.fr/", "sauts": [{ "url": "http://ex.fr/", "statut": 301 }, { "url": "https://ex.fr/", "statut": 200 }] }],
  "gsc": {
    "courant": [{ "requete": "…", "page": "https://ex.fr/", "appareil": "MOBILE", "clics": 3, "impressions": 90, "position": 4.2 }],
    "base": [], "pages_90j": [], "inspections": [], "sitemaps": [], "apparences": [["FAQ_RICH_RESULT", 120]]
  },
  "ga4": { "courant": [{ "page_entree": "/", "source": "chatgpt.com", "canal": "Referral", "sessions": 12 }], "base": [], "sur_90j": [] },
  "crux": [{ "cible": "https://ex.fr/", "niveau": "url", "lcp_ms": 2100, "inp_ms": 180, "cls": 0.05 }],
  "crux_absents": [],
  "psi": [{ "url": "https://ex.fr/", "strategie": "mobile", "audits": { "seo": { "document-title": 1 } } }],
  "trends": [{ "terme": "…", "mois": [["2025-01", 40]] }],
  "seuils": { "title_max": 60, "densite_max": 3.0 }
}
```

Les réponses brutes des API Google se convertissent avec `rgaa_seo::depuis_google` :

| Fonction | Réponse Google |
|---|---|
| `lignes_gsc` | `searchAnalytics.query` (`rows`, avec l'ordre des dimensions) |
| `inspection` | `urlInspection.index.inspect` |
| `sitemaps` | `sitemaps.list` |
| `lignes_ga4` | `properties.runReport` (`landingPage`, `sessionSource`, `sessionDefaultChannelGroup` ; `sessions`, `engagementRate`, `keyEvents`) |
| `psi` | `runPagespeed` |
| `crux` | `records:queryRecord` |

Google Trends n'a pas de connecteur : l'API officielle est en alpha et son accès est sur demande. Aucune collecte par scraping n'est faite. La section `trends` accepte une série exportée.

## Onboarding d'une agence

1. **Projet Google Cloud de l'agence**, un seul pour tous les clients. API à activer : Search Console (`searchconsole.googleapis.com`), Google Analytics Data (`analyticsdata.googleapis.com`), Google Analytics Admin (`analyticsadmin.googleapis.com`), PageSpeed Insights (`pagespeedonline.googleapis.com`), Chrome UX Report (`chromeuxreport.googleapis.com`).
2. **Client OAuth Web.** Scopes `webmasters.readonly` et `analytics.readonly`. Le catalogue des connecteurs refuse tout autre scope. Ces scopes sont sensibles : en mode « External », l'application reste en test (100 utilisateurs test au plus) tant que Google ne l'a pas validée. Variables : `RGAA_GOOGLE_OAUTH_CLIENT_ID`, `RGAA_GOOGLE_OAUTH_CLIENT_SECRET`.
3. **Consentement de chaque client.** L'accord `search-console` couvre aussi URL Inspection et Sitemaps (`Connecteur::ACCORD`). Le jeton de rafraîchissement va dans `MagasinJetons`.
4. **Clé d'API PSI/CrUX.** Une clé par agence, restreinte aux deux API et à l'IP du serveur. Elle est lue dans cet ordre : credential systemd `google_api_key`, variable `RGAA_GOOGLE_API_KEY`, trousseau (service `rgaa`, élément `google_api_key`), puis fichier `~/.rgaa/google_api_key` (0600). `rgaa seo cle definir` écrit dans le trousseau sous macOS et Windows, et dans ce fichier sous Linux, où le trousseau noyau s'efface au redémarrage. Elle part dans l'en-tête `X-goog-api-key`, jamais dans l'URL. Rotation conseillée : tous les 90 jours.
5. **Diagnostic.** `rgaa seo verifier --url https://site-du-client/` doit afficher OK partout. Un 404 CrUX signifie « pas assez de trafic » : `non_evalue`, pas un échec.

Les fichiers JSON de compte de service ne sont pas pris en charge : l'accès passe par l'OAuth de chaque client.

## Score AEO/GEO (#1052)

`rgaa seo score-ia` pose côte à côte deux scores, jamais fusionnés et sans effet sur le score RGAA :

- **`technical_readiness`** : part des observations SEO de l'audit à l'état `observed`, par axe (robots IA, llms.txt, écart brut/rendu, JSON-LD, sitemap), puis moyenne des axes évalués à poids égaux. Les axes, leurs sources et leurs poids sont dans `crates/rgaa-seo/aeo-geo-poids.json`, dont la version figure dans chaque résultat. Une observation `unknown` sort du dénominateur ; un axe sans mesure vaut `non_evalue`.
- **`observed_visibility`** : part des prompts importés où une URL du site est citée comme source (`urls_citees`), avec la part des mentions (domaine ou `--marque` dans la réponse) à côté. La position est enregistrée, hors score. Ventilation par assistant, modèle, version du modèle, langue, pays, région, intention et date ; un champ absent va sous `non_evalue`.

Chaque score dit sa couverture, par exemple « 62/100 sur 4 assistants évalués sur 6 » (les assistants attendus sont dans le fichier de poids).

Import, schéma v1 : `{ "version_schema": 1, "observations": [ { "assistant", "modele", "version_modele", "langue", "pays", "region", "intention", "date", "prompt", "reponse", "urls_citees": [], "position" } ] }`, ou le CSV équivalent (en-tête aux mêmes noms, URLs séparées par des espaces ou `|`). Une ligne sans assistant, date, prompt ou réponse, ou d'intention hors de la liste fermée (`informationnelle`, `navigationnelle`, `transactionnelle`, `locale`, `non_classee`), est rejetée et listée. Le résultat `--json` contient le snapshot figé (réponses brutes et leur SHA-256, empreinte de l'ensemble) : le rejouer redonne le même score, et une nouvelle observation donne une autre empreinte.

Le fichier d'import reste sur le poste de qui l'a importé ; aucune interrogation active des assistants n'est faite.

Dans le rapport HTML client (et son PDF), `rgaa audit report --format html --input <bundle> --aeo-observations <fichier> [--aeo-marque <nom>]` ajoute une section « Score AEO/GEO » après les observations SEO / AEO : les deux scores, leur couverture, le détail par axe et la ventilation. Sans `--aeo-observations`, le rapport est inchangé.

## Limites connues

- Dans le cycle d'audit (crawl), l'instantané reçoit les pages avec leurs en-têtes, le `robots.txt` de l'origine du site, `/sitemap.xml`, `/llms.txt` : fichiers déjà lus par l'audit, aucune requête en plus. Un fichier absent, en erreur, tronqué, redirigé vers l'accueil ou servi en HTML est laissé hors de l'instantané : ses contrôles rendent `non_evalue`. Le journal réseau, les variantes d'origine, la profondeur et le rendu ne sont pas transmis. Le crawl ne garde pas le statut de chaque saut : une page redirigée reste `reponse_inconnue` et aucune chaîne n'est inventée (T12, T13 non évalués). Les audits d'une seule page n'appellent pas `rgaa-seo`.
- L'import GSC/GA4 par OAuth est fait par `rgaa-connecteurs`, mais l'assemblage automatique d'un instantané à partir d'un compte client n'existe pas encore : il faut convertir les réponses avec `depuis_google`.
- La lisibilité (Flesch, Kandel-Moles) et la voix passive utilisent un découpage syllabique approché, documenté dans `texte.rs` ; ce sont des repères.

## Missions

`rgaa_seo::missions` range par mission les résultats **retenus** à la revue. Les rattachements et les déclencheurs de chaque offre sont commerciaux : ils vivent dans un fichier TOML **hors de ce dépôt**, dont `RGAA_SEO_MISSIONS` donne le chemin. Sans lui, le regroupement est refusé ; il n'y a aucun rattachement par défaut.

Exemple **fictif** (il ne décrit aucune offre, et ses noms sont à remplacer par ceux du référentiel) :

```toml
[[mission]]
id = "mission-fictive"
intitule = "Mission fictive"
familles = ["famille-fictive"]   # valeurs de `famille` dans le référentiel
controles = ["X01"]              # identifiants ; priment sur les familles
# L'offre est proposée dès qu'un résultat retenu correspond à l'un d'eux.
declencheurs = [{ nature = "recommandation", verdict = "a_revoir" }]
```

- Une mission a au moins une famille ou un contrôle, et au moins un déclencheur. Une famille ou un contrôle ne se cite qu'une fois ; un champ inconnu est refusé.
- `nature` vaut `exigence`, `recommandation` ou `repere` ; `verdict` est l'un des six ci-dessus.
- Une famille ou un contrôle absent du référentiel est refusé.
- Un résultat n'est retenu que si la dernière décision sur sa page, sa preuve, son verdict et la version de son contrôle est « retenir ». Une décision à la date illisible fait refuser le regroupement.
- `missions` contient toute mission qui a au moins un résultat retenu, avec tous ses résultats retenus ; les déclencheurs ne règlent que son drapeau `offre_proposee`. `non_rattaches` contient les résultats retenus sans mission.

C'est une fonction pure : les résultats SEO et les décisions de revue ne sont pas encore enregistrés, et les signatures des décisions sont à vérifier par l'appelant.
