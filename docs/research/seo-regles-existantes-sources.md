# Règles SEO « existantes » : lesquelles ont une source publiée ? (ticket #929)

Date : 2026-12-15 · Branche : `research/seo-regles-existantes` · Pages ouvertes le 2026-12-15.
Catalogue lu : `rgaa-rs/crates/rgaa-seo/regles.toml` sur `origin/feat/seo-regles-deterministes`.
Périmètre : les 17 règles `moteur = "existant"`, hors du périmètre du ticket #921 (note `seo-sources-des-regles-norme.md`).
Définitions (ticket #924) : **exigence** = la source dit obligatoire, ou page exclue / non éligible sinon ; **recommandation** = la source conseille sans condition ; **repère** = aucune source, seuil ou usage de métier.

## Réponse

Sur 17 règles : **5 exigences, 4 recommandations, 8 repères.** Neuf règles ont un code qui ne suit pas le classement.

| Règle | Classement proposé | Source principale | Écart avec le catalogue | Code cohérent ? |
|---|---|---|---|---|
| T01 robots.txt 200 | exigence (portée réduite) | Google, spécification robots.txt | Le catalogue demande 200. Google traite un 4xx comme « pas de robots.txt » : ce n'est pas une panne. Seuls 5xx, 429 et erreurs réseau bloquent l'exploration. | Oui : le code ne juge pas le statut, il l'enregistre |
| T06 URL du sitemap en 200 | exigence | Google, exigences techniques | Aucun | Surtout oui. Un 403 ou un 3xx sont « observés », seuls 404 et 410 sont des écarts |
| T07 sitemap non redirigé | recommandation | Google, aide Search Console (sitemaps) | La source vise les URL listées et dit « replace », pas « interdit ». L'intitulé ne dit pas s'il parle du fichier ou des URL listées. | Non : une URL listée qui redirige est « observée », aucun constat |
| T11 page en 2xx | exigence | Google, exigences techniques | La source dit « 200 », le catalogue dit « 2xx » (plus large, donc plus tolérant) | Partiel : 404 et 410 seulement ; 403, 401 non signalés ; 5xx « à revoir » |
| T24 certificat TLS, 14 jours | repère (la seule validité est une recommandation) | RFC 5280 (période de validité) | « ≥ 14 jours » : aucune source. « Chaîne complète » : non évalué par le code. | Non : validité jugée « échec », seuil 14 j absent du code (« à fixer par l'agence ») |
| T25 HSTS présent | recommandation | web.dev (Google), Enable HTTPS | Le code ajoute max-age ≥ 1 an, seuil de la liste de préchargement, qui est facultative | Non : absence ou max-age court = « échec » |
| T27 HTML tronqué à 256 Kio | repère | Google, Googlebot | 256 Kio est la limite de capture de l'outil ; Google lit 2 Mo | Oui : « à revoir » |
| S01 JSON-LD lisible | exigence | W3C, JSON-LD 1.1 | La source exige un JSON valide, et plus (nœud unique, etc.) : le catalogue est plus étroit, pas plus large | Oui, prudent : l'observation reste « à revoir » |
| A01 accès robots IA | recommandation (robots de recherche) ; repère (robots d'entraînement) | OpenAI, Perplexity, Anthropic, Google, Apple, Common Crawl | La liste est sourcée. Aucune source ne demande d'autoriser les robots d'entraînement. | Non : tout blocage = « issue », y compris GPTBot, ClaudeBot, CCBot |
| A03 llms.txt | repère | Google, fonctions IA ; llmstxt.org | 256 Kio est la limite de lecture de l'outil. llms.txt est une proposition, Google l'ignore. | Oui : jamais « issue » |
| A11 brut = rendu | repère | Google, bases du SEO JavaScript | Google indexe le rendu ; aucune source ne demande brut = rendu | Oui : toujours « à revoir » |
| Q01 striking distance | repère | aucune source trouvée | Catalogue : positions 11 à 20. Code : 5 à 20, 100 impressions | Non : catalogue et code divergent |
| Q02 cannibalisation | repère | aucune source trouvée | Seuil « deux pages » inventé | Oui : constat d'opportunité |
| Q03 gap de couverture | repère | aucune source trouvée | Définition de métier | Oui |
| Q12 données plus anciennes que J-3 | recommandation | Google, guide Search Analytics | La source dit « typiquement 2-3 jours » ; J-3 est le haut de la fourchette | Oui : constante de 3 jours |
| Y07 balise GA4 présente | repère | Google, installation de la balise | La source dit « sur chaque page que vous voulez mesurer » : aucune obligation d'avoir GA4 | Non vérifié : aucune détection de balise GA4 trouvée dans la branche |
| Y08 GA4 avant consentement | exigence (cadre juridique, pas moteur) | CNIL, « Que dit la loi » | Le catalogue vise GA4 ; la CNIL parle de « traceurs » et prévoit des exemptions de mesure d'audience | Partiel : liste de traceurs connus, pas propre à GA4 |

## Détail par règle

Les phrases sont copiées mot pour mot, en anglais sauf la CNIL. « Non affichée » : la page ne montre pas de date.

### T01 : robots.txt récupérable (200) sur chaque origine ; erreur ou absence distinguées
- **Source** : https://developers.google.com/crawling/docs/robots-txt/robots-txt-spec (mise à jour 2026-12-04, lue 2026-12-15).
- **Phrases** : « Google's crawlers treat all 4xx errors, except 429, as if a valid robots.txt file didn't exist. » et « If there's no cached version available, Google stops crawling the site. » (pour 5xx et 429). La RFC 9309 §2.3.1.4 dit : « the crawler MUST assume complete disallow » en cas d'erreur serveur ou réseau.
- **Va plus loin que la source** : oui. Un robots.txt absent (404) est licite ; le catalogue le range avec les erreurs, tout en demandant de les distinguer, ce qui est juste.
- **La source ne publie pas** : qu'un robots.txt soit obligatoire.
- **Classement** : exigence, limitée à « pas de 5xx, 429 ni erreur réseau ».
- **Code** : `pipeline.rs` (`seo_robots_observations`) enregistre `http_status` et le droit d'accès par robot ; il ne conclut rien sur le statut lui-même. Cohérent.

### T06 : chaque URL du sitemap répond 200 en fin de chaîne
- **Source** : https://developers.google.com/search/docs/essentials/technical (2025-12-18). Aide Search Console : https://support.google.com/webmasters/answer/7451001 (date non affichée).
- **Phrases** : « Google only indexes pages that are served with an HTTP 200 (success) status code. » ; « Google encountered an error when attempting to crawl a URL in your sitemap. »
- **Va plus loin** : non. **Non publié** : aucune limite sur le nombre d'URL contrôlées ; le code contrôle un nombre borné d'URL (HEAD).
- **Classement** : exigence.
- **Code** : 404 et 410 = « issue », 5xx et erreur réseau = « à revoir », reste « observé ». 401, 403 et 3xx sans arrivée en 200 ne sont pas signalés : écart.

### T07 : URL du sitemap non redirigée
- **Source** : https://support.google.com/webmasters/answer/7451001 (date non affichée).
- **Phrases** : « We suggest that you replace any redirect URLs in your sitemaps with the URLs that should actually be crawled. » ; pour l'adresse soumise : « Redirects are not followed. »
- **Va plus loin** : le mot « non redirigée » en fait une règle binaire ; la source suggère. La seconde phrase décrit le rapport Search Console, pas Googlebot.
- **Classement** : recommandation.
- **Code** : le fichier sitemap hors 200 (donc redirigé) = « à revoir » ; les URL listées qui redirigent = « observé ». Aucun « non conforme » : compatible avec une recommandation, mais le second cas n'est pas relevé.

### T11 : page auditée, statut final 2xx
- **Source** : https://developers.google.com/search/docs/essentials/technical (2025-12-18).
- **Phrase** : « Google only indexes pages that are served with an HTTP 200 (success) status code. »
- **Va plus loin** : non, il est plus tolérant (2xx au lieu de 200). **Non publié** : le sort des 201, 204, 206.
- **Classement** : exigence.
- **Code** : voir T06 ; un 403 de page auditée n'est pas signalé.

### T24 : certificat TLS valide, chaîne complète, ≥ 14 jours avant expiration
- **Sources** : https://www.rfc-editor.org/rfc/rfc5280.html (2008) ; https://web.dev/articles/enable-https (date affichée 2015-03-27, lue 2026-12-15).
- **Phrases** : « The validity period for a certificate is the period of time from notBefore through notAfter, inclusive. » ; « Don't enable HSTS until you're certain your site operation is robust enough to avoid ever deploying HTTPS with certificate validation errors. »
- **Va plus loin** : oui. « 14 jours » : **aucune source trouvée**. « Chaîne complète » : aucune source lue ; le code ne la juge pas (`rgaa-audit-securite/src/lib.rs` : « La confiance de la chaîne TLS n'est pas jugée »).
- **Non publié** : que Google Search exige un certificat valide pour indexer (la page « page experience » renvoie seulement vers le rapport HTTPS).
- **Classement** : repère pour le seuil et la chaîne ; la validité seule est une recommandation (RFC 5280 définit la période, ne l'impose pas à un site).
- **Code** : `certificat.rs` rend « échec » si expiré (non conforme sur une recommandation) ; l'échéance conclut « à revoir » faute de seuil (`controles.toml` : « à fixer par l'agence »). Le 14 du catalogue n'existe pas dans le code.

### T25 : en-tête HSTS présent
- **Sources** : https://web.dev/articles/enable-https (2015-03-27) ; https://hstspreload.org/ (date non affichée) ; RFC 6797.
- **Phrases** : « Use HTTP Strict Transport Security (HSTS) to avoid the cost of the 301 redirect. » ; « The max-age must be at least 31536000 seconds (1 year). » (condition d'entrée dans la liste de préchargement seulement).
- **Va plus loin** : le code (pas le catalogue) ajoute le seuil d'un an, qui ne vaut que pour le préchargement.
- **Non publié** : que HSTS soit obligatoire, ou qu'il compte pour le référencement.
- **Classement** : recommandation.
- **Code** : absent, ou max-age < 1 an = « échec ». Incohérent avec « jamais non conforme ».

### T27 : HTML brut tronqué à 256 Kio : needs_review
- **Source** : https://developers.google.com/search/docs/crawling-indexing/googlebot (2026-02-03).
- **Phrase** : « Googlebot crawls the first 2MB of a supported file type » (la même page annonce « up to 15MB » dans son résumé : contradiction interne).
- **Va plus loin** : oui. 256 Kio est une limite de capture de l'outil (`rgaa-spider`, `HTML_TRUNCATE_LEN`), pas de Google.
- **Classement** : repère.
- **Code** : « à revoir » seulement. Cohérent.

### S01 : chaque bloc application/ld+json se lit comme du JSON
- **Sources** : https://www.w3.org/TR/json-ld11/ (Recommandation du 16 juillet 2020) ; https://developers.google.com/search/docs/appearance/structured-data/intro-structured-data (2025-12-10).
- **Phrases** : « A JSON-LD document MUST be valid JSON text as described in [RFC8259] » ; « as long as the markup is valid and properly implemented per the feature's documentation. »
- **Va plus loin** : non. **Non publié** : la conséquence pour le classement ; côté Google, l'effet est sur l'éligibilité aux résultats enrichis, pas sur l'indexation.
- **Classement** : exigence.
- **Code** : `seo_content.rs` analyse chaque bloc avec `serde_json` ; un bloc tronqué est « incomplet », pas « erreur ». L'observation de l'orchestrateur reste « à revoir » : prudent, jamais « non conforme ».

### A01 : accès par robot IA (autorisé, bloqué, inconnu)
- **Sources** : https://developers.openai.com/api/docs/bots ; https://docs.perplexity.ai/guides/bots ; https://support.claude.com/en/articles/8896518-does-anthropic-crawl-data-from-the-web-and-how-can-site-owners-block-the-crawler ; https://developers.google.com/crawling/docs/crawlers-fetchers/google-common-crawlers (2026-12-04) ; https://support.apple.com/en-us/119829 ; https://commoncrawl.org/ccbot. Dates non affichées sauf Google.
- **Phrases** : OpenAI : « we recommend allowing OAI-SearchBot in your site's robots.txt file » ; « Disallowing GPTBot indicates a site's content should not be used in training generative AI foundation models. » Perplexity : « we recommend allowing PerplexityBot in your site's robots.txt file ». Anthropic : « may reduce your site's visibility and accuracy in user search results. » (pour Claude-SearchBot). Apple : « by disallowing Applebot-Extended in the robots.txt file. » Google : « Google-Extended doesn't have a separate HTTP request user agent string. »
- **Va plus loin** : l'intitulé liste des jetons, tous publiés. Le verdict « bloqué = écart » dépasse les sources pour les robots d'entraînement : bloquer est présenté comme un choix du site.
- **Non publié** : que bloquer un robot d'entraînement nuise ; que ChatGPT-User ou Claude-User respectent robots.txt (OpenAI écrit « robots.txt rules may not apply » pour ChatGPT-User).
- **Classement** : recommandation pour les robots de recherche (OAI-SearchBot, PerplexityBot, Claude-SearchBot) ; repère pour les robots d'entraînement (GPTBot, ClaudeBot, Google-Extended, Applebot-Extended, CCBot).
- **Code** : « bloqué » devient « issue » pour tous (`pipeline.rs`). Je n'ai pas vérifié si une étape ultérieure distingue l'usage (le champ `usage` existe dans `controles.toml`).

### A03 : llms.txt lu, borné à 256 Kio
- **Sources** : https://developers.google.com/search/docs/appearance/ai-features (2026-12-02) ; https://llmstxt.org/ (date non affichée).
- **Phrases** : « You don't need to create new machine readable files, AI text files, markup, or Markdown to appear in Google Search » ; « A proposal to standardise on using an /llms.txt file ».
- **Va plus loin** : 256 Kio est la limite de lecture de l'outil (`LIMITE_OCTETS_DECODED`).
- **Classement** : repère. llms.txt est une proposition, pas un standard ; Google l'ignore.
- **Code** : état « lu » = « à revoir », jamais « issue ». Cohérent.

### A11 : titre, titres et texte principal identiques entre HTML brut et rendu
- **Source** : https://developers.google.com/search/docs/crawling-indexing/javascript/javascript-seo-basics (2026-03-04).
- **Phrase** : « Google can only see content that's visible in the rendered HTML. »
- **Va plus loin** : oui. Google indexe le rendu ; aucune source lue ne demande que le brut soit égal au rendu. Pour les robots IA : **aucune source trouvée**.
- **Classement** : repère.
- **Code** : toujours « à revoir », jamais conforme. Cohérent.

### Q01, Q02, Q03 : striking distance, cannibalisation, gap de couverture
- **Sources** : aucune source trouvée. J'ai lu la documentation Search Console et API ; elle définit position et impressions, pas ces notions.
- **Va plus loin** : tous les seuils (11 à 20, 100 impressions, « deux pages ») sont de métier.
- **Classement** : repère pour les trois.
- **Code** : `rgaa-research/src/regles.rs` produit des constats d'opportunité (pas de verdict conforme). Cohérent, mais Q01 : le code retient les positions 5 à 20 (`position_min: 5`), le catalogue 11 à 20.

### Q12 : données plus anciennes que J-3 : needs_review
- **Source** : https://developers.google.com/webmaster-tools/v1/how-tos/all-your-data (2025-08-28).
- **Phrase** : « Data is typically available after 2-3 days »
- **Va plus loin** : un peu : « typically » devient un seuil fixe de 3 jours.
- **Classement** : recommandation (information de disponibilité, sans condition).
- **Code** : `DECALAGE_FRAICHEUR_JOURS = 3` (`rgaa-connecteurs`). Je n'ai pas relevé où le « à revoir » est émis.

### Y07 : balise GA4 absente d'une page auditée
- **Source** : https://developers.google.com/tag-platform/gtagjs/install (2026-11-06).
- **Phrase** : « place the snippet on every page you want to track. »
- **Va plus loin** : oui. La source est conditionnelle (« pages you want to track ») ; elle ne dit pas qu'un site doit avoir GA4.
- **Classement** : repère.
- **Code** : je n'ai trouvé aucune détection de balise GA4 dans la branche (seulement des listes de traceurs connus et les lignes GA4 de `rgaa-seo`).

### Y08 : GA4 chargé avant le consentement
- **Sources** : https://www.cnil.fr/fr/cookies-et-autres-traceurs/regles/cookies/que-dit-la-loi (date non affichée) ; https://www.cnil.fr/fr/cookies-et-autres-traceurs/regles/cookies-solutions-pour-les-outils-de-mesure-daudience.
- **Phrase** : « les internautes doivent être informés et donner leur consentement préalablement au dépôt et à la lecture de certains traceurs »
- **Va plus loin** : oui. La CNIL vise « certains traceurs » et admet une exemption pour la mesure d'audience sous conditions ; je n'ai pas lu de texte qui classe GA4 nommément.
- **Classement** : exigence, mais juridique (régulateur), pas édictée par un moteur ni un standard de recherche. À arbitrer.
- **Code** : `rgaa-audit-traceurs` repère des requêtes vers des domaines de la liste avant consentement (« inventaire minimum ») ; pas propre à GA4.

## Règles dont le code est à corriger

T24, T25 (verdict « échec » sur une recommandation), T07 (URL listées non relevées), T11 et T06 (401, 403, 3xx), A01 (robots d'entraînement), Q01 (seuils), Y07 (détection absente), Y08 (pas propre à GA4).

## Méthode et limites

- Chaque page citée a été téléchargée le 2026-12-15 ; un script a vérifié que chaque phrase anglaise figure telle quelle dans la page, aux espaces et apostrophes près. La phrase de la CNIL a été lue dans la page.
- Code lu sur `origin/feat/seo-regles-deterministes`, sans exécution. Les règles « existantes » n'ont pas d'implémentation unique ; le rattachement règle-code (`pipeline.rs`, `rgaa-audit-securite`, `rgaa-audit-traceurs`, `rgaa-collecteur-domaine`, `rgaa-research`) vient de la lecture, pas d'un lien dans le catalogue.
- Non vérifié : la page Google « Googlebot » affiche à la fois 2 Mo (corps) et 15 Mo (résumé) ; l'effet d'un certificat expiré sur l'indexation par Google ; le texte exact des RFC 6797 sur HSTS (utilisée seulement comme référence du protocole) ; si Y08 couvre GA4 dans l'inventaire de traceurs ; le traitement de A01 par usage.
- Je n'ai pas fait de recherche web généraliste : « aucune source trouvée » (Q01 à Q03, seuil de 14 jours) signifie que les pages primaires consultées n'en contiennent pas, pas qu'il n'en existe aucune.
