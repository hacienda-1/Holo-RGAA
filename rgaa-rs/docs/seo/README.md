# Domaine SEO, AEO, GEO et données structurées

Les règles vivent dans la crate `rgaa-seo`. Le catalogue est `crates/rgaa-seo/regles.toml` (v1, 173 règles, IDs stables) :

- `moteur = "seo"` : 146 règles évaluées par `rgaa-seo` ;
- `moteur = "existant"` : 17 règles déjà produites ailleurs (domaine `seo` de l'orchestrateur, `rgaa-research`, `rgaa-audit-traceurs`) ;
- `moteur = "rgaa"` : 10 règles portées par le moteur RGAA, croisées sans double comptage.

Le test `crates/rgaa-seo/tests/couverture.rs` échoue si une règle du moteur `seo` n'est jamais émise sur l'instantané de référence. Il échoue aussi si une règle est émise hors du catalogue.

## Ce qui rend une règle déterministe

- Les règles sont des fonctions pures d'un **instantané** figé. Le rapport porte le SHA-256 de cet instantané : deux rapports au même hash sont identiques.
- Toutes les dates partent de `instantane.date`. Aucune ne vient de l'horloge.
- Il y a quatre verdicts : `conforme`, `non_conforme`, `needs_review`, `non_applicable`. Il n'y a **aucun score agrégé**, seulement des comptes par famille.
- Une règle `heuristique` (seuil éditorial, réglable dans `seuils`) ne rend jamais `non_conforme` : un écart vaut `needs_review`. Une règle `norme` suit un seuil publié par Google, web.dev ou le W3C.
- Les requêtes Search Console ne sortent qu'en empreinte `sha256:…`.
- Aucun LLM n'intervient dans un verdict.

## Surfaces

| Surface | Ce qu'elle fait | Réseau |
|---|---|---|
| Audit (`domains: ["seo"]`) | Évalue les pages déjà capturées par le spider ; une `DomainObservation` par constat, `source = "regles-seo:<ID>"` | aucun appel en plus |
| MCP `seo.list_rules` | Catalogue (libre) | non |
| MCP `seo.evaluate` | Rapport complet d'un instantané (licence `Research`) | non |
| MCP `seo.collect_performance` | Sections `psi`, `crux`, `crux_absents` pour une URL (licence `Research`) | PSI + CrUX |
| `rgaa seo regles` | Catalogue, filtrable par `--famille` | non |
| `rgaa seo evaluer <fichier>` | Rapport texte ou `--json` ; code de sortie 1 s'il y a un `non_conforme` | non |
| `rgaa seo collecter-perf <url>` | Comme `seo.collect_performance` | PSI + CrUX |
| `rgaa seo cle definir` / `etat` | Range la clé d'API (trousseau ; sous Linux `~/.rgaa/google_api_key` en 0600) / dit où elle est trouvée | non |
| `rgaa seo verifier [--url]` | Diagnostic d'onboarding | PSI + CrUX avec `--url` |

## Format de l'instantané

Seuls `date` et `site` sont obligatoires. Chaque section absente désactive les règles qui la lisent ; elle ne produit pas d'échec.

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
5. **Diagnostic.** `rgaa seo verifier --url https://site-du-client/` doit afficher OK partout. Un 404 CrUX signifie « pas assez de trafic » : `needs_review`, pas un échec.

Les fichiers JSON de compte de service ne sont pas pris en charge : l'accès passe par l'OAuth de chaque client.

## Limites connues

- Dans le cycle d'audit, seules les règles qui lisent le HTML capturé s'appliquent. Les en-têtes, redirections, journal réseau, robots.txt et sitemaps ne sont pas encore transmis à `rgaa-seo` ; les règles concernées se taisent faute de donnée. Les pages y sont marquées `reponse_inconnue` : une règle qui suppose l'absence de `X-Robots-Tag: noindex` ou de redirection (T09, O13) rend `needs_review` au lieu de `conforme`.
- L'import GSC/GA4 par OAuth est fait par `rgaa-connecteurs`, mais l'assemblage automatique d'un instantané à partir d'un compte client n'existe pas encore : il faut convertir les réponses avec `depuis_google`.
- La lisibilité (Flesch, Kandel-Moles) et la voix passive utilisent un découpage syllabique approché, documenté dans `texte.rs` ; ce sont des heuristiques.
