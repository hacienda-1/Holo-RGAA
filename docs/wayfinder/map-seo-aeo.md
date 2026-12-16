# Wayfinder Map — SEO technique et lisibilité IA (AEO)

> Label: `wayfinder:map` · Tracker: GitHub (`#626` parent, issues d'exécution liées ci-dessous)
> Source: `docs/strategy/PRD-holo-plateforme.md` §5.2 et §8.3, snapshot `master` @ `6522d465` (merge de #839). PR #867 (`d7f38130`) porte les corrections de revue CodeRabbit et reste ouverte. PR #907 porte les règles et la configuration AEO par organisation; les corrections de sa revue CodeRabbit et leur CI sont en cours. État vérifié le 2026-12-14.

> **Périmètre rouvert le 2026-12-15.** La carte qui fait foi est l'issue [#626](https://github.com/hacienda-1/Holo-RGAA/issues/626) : elle couvre désormais toute l'offre SEO pour les agences. Search Console, GA4 et la vérification de tout le vocabulaire Schema.org y entrent, ce qui remplace les exclusions correspondantes ci-dessous. Ce fichier reste l'historique de la première tranche (#835 à #837, #827).

## Destination

Un domaine `seo` intégrable au cycle d'audit qui expose des preuves techniques reproductibles sur l'accès des robots IA et la découvrabilité des pages. La carte est fermée quand le périmètre, l'ordre d'exécution et les exclusions sont décidés. L'implémentation est décrite dans [`2026-12-11-seo-aeo-domain-design.md`](../superpowers/specs/2026-12-11-seo-aeo-domain-design.md) et suivie dans les issues GitHub.

## Notes

- Domaine: famille Visibilité, exigence F-VISD-4. Le terme AEO désigne ici la lisibilité mesurable d'un site pour les moteurs de réponse, pas sa position dans leurs réponses.
- Snapshot `master` vérifié: `6522d465`, merge de la PR #839. Le cycle d'audit contient maintenant robots IA, contrôle sitemap, statuts/redirections, HTML brut/rendu, JSON-LD, lecture `llms.txt` et import/croisement initial Search Console. Les issues #835–#837 restent ouvertes dans GitHub; leur code est dans `master`, mais les issues ne sont pas déclarées closes.
- Briques utilisées: `rgaa-audit-lisibilite-ia`, `rgaa-collecteur-domaine`, `rgaa-spider` et le helper sitemap de `rgaa-orchestrator/src/sitemap_links.rs`. L'import GSC est exposé par `POST /v1/research/search-console/import`; `POST /v1/research/search-console/audits/:audit_id/cross-check` croise l'export exact avec l'audit persisté du même tenant, sous les mêmes couches d'authentification/licence et le plafond de 8 Mio.
- Backlog: #626 reste l'issue parent ouverte. La PR #907 ajoute une migration et des routes admin par organisation pour sauvegarder, valider et activer/désactiver une configuration AEO. Les règles TOML sont versionnées; l'activation exige une offre du catalogue et un levier portant les données de revue humaine. Le croisement GSC utilise cette configuration pour produire les opportunités. #827 reste ouverte jusqu'à revue, CI, fusion et validation avec les données de l'agence. L'absence de preuve SEO, une ligne query-only ou un robot interdit/inconnu reste à revoir; seules les empreintes des requêtes sont exposées. Les dépendances #746 et #742 sont fusionnées.
- Vérification GitHub du 2026-12-14 : #626, #827 et #835–#837 restent ouvertes. PR #839 est fusionnée dans `master` (`6522d465`). PR #867 (`d7f38130`) est ouverte et mergeable; ses checks Build & Test, Clippy, Format, E2E navigateur et garde Windows passent. CodeRabbit et Smoke Test sont indiqués `skipping`; les fils de revue CodeRabbit ont reçu une réponse et sont résolus. PR #907 est ouverte; ses checks CodeRabbit, Build & Test, Clippy et Format passent, avec deux jobs Windows encore en cours au dernier relevé. Les 17 fils CodeRabbit de #907 restent à corriger/résoudre. Le test PostgreSQL n'a pas été exécuté localement faute de `DATABASE_URL`.
- Les issues restent distinctes de l'état du code: #835–#837 sont implémentées dans `master` via #839, mais ouvertes; #827 contient l'import/croisement initial dans `master`, tandis que les règles catalogue et la configuration par organisation sont soumises dans #907. Ne fermer aucune issue avant revue, CI complète sur le nouveau code, fusion et preuve d'exécution requise.

### Décisions de cadrage

- **Aucune note de visibilité IA ni aucun classement dans les réponses d'assistants.** Les sorties sont des observations vérifiables par URL avec leurs limites.
- **`llms.txt` est lu seulement.** Holo ne le génère ni ne le modifie.
- **Réutiliser les audits robots IA et la vérification de liens existants.** Ne pas créer un deuxième parseur `robots.txt` ni un second client de liens.
- **Pas de crawl sans bornes.** Réutiliser les garde-fous d'egress du spider/collecteur; les liens audités restent même-hôte, plafonnés, et soumis à `robots.txt`.
- **Une preuve absente ou incomplète ne vaut pas conformité.** Le résultat reste à revue/inconnu, avec la cause.
- **Diff HTML déterministe, sans seuil agrégé.** Extraire du HTML brut et du DOM rendu le titre (`title`), les titres de section (`h1`–`h6`, avec niveau et ordre du DOM) et le texte principal (`main`, sinon `article`; aucun repli sur `body`). Normaliser chaque valeur en décodant les entités HTML, en normalisant Unicode NFC, en remplaçant les suites d'espaces par une espace et en supprimant les espaces de début/fin; comparer par égalité exacte, champ par champ, sans similarité ni score. Classer chaque champ `identique`, `rendu_seulement`, `brut_seulement`, `different` ou `absent_des_deux`. Un champ non vide uniquement dans le rendu est un ajout rendu directement observé; une différence n'est pas un verdict de conformité. Si tous les champs sont absents des deux côtés, émettre `needs_review` (aucun contenu comparable). HTML brut tronqué: résultat incomplet/`needs_review`, même si des différences ont été observées. Les fixtures couvrent ces cas et les valeurs identiques après normalisation.
- **Taille de `llms.txt`.** Lecture bornée à 256 KiB décodés, alignée sur le plafond HTML brut de Spider. À la limite exacte, la réponse est complète; à partir de 262 145 octets, conserver/hash le préfixe de 262 144 octets, marquer `needs_review` et ne prétendre connaître que `decoded_size_bytes_at_least=262145`.
- **Search Console et les recommandations de contenu sont hors de ce domaine.** Le croisement de gaps reste suivi par #827 et requiert aussi l'export GSC haché; la disponibilité des observations SEO ne suffit pas.

## Décisions du PRD et preuves déjà livrées

- [PRD plateforme v2.9 brouillon (v2.6 brouillon historique)](../strategy/PRD-holo-plateforme.md): F-VISD-4 actualisée; #626 suivie comme parent, #827 comme dépendance aval; observations SEO séparées des métriques RGAA. Le PRD précise l'ordre #835 → #836 → #837 et l'état de livraison ouvert.
- [Spec du domaine](../superpowers/specs/2026-12-11-seo-aeo-domain-design.md): contrat, preuves, limites de collecte et séquence d'implémentation.
- [#746](https://github.com/hacienda-1/Holo-RGAA/pull/746): contrôle des directives `robots.txt` par robot IA fusionné.
- [#616](https://github.com/hacienda-1/Holo-RGAA/pull/616): journal réseau Obscura fusionné; branchement à l'audit restant.

## Execution slices

| Ordre | Slice | Issue | Dépendance / sortie |
|---|---|---|---|
| 1 | Intégrer robots IA, vérification sitemap et statuts/redirections dans le domaine `seo` | #626 (parent), [#835](https://github.com/hacienda-1/Holo-RGAA/issues/835) | Réutilise #746 et `sitemap_links`; débloque l'intégration aval de #827 |
| 2 | Comparer HTML brut/rendu et exposer les données structurées utiles | [#836](https://github.com/hacienda-1/Holo-RGAA/issues/836) | Réutilise le HTML borné du spider et les observations Obscura; verdicts déterministes |
| 3 | Lire `llms.txt` avec limites et preuve | [#837](https://github.com/hacienda-1/Holo-RGAA/issues/837) | Collecte lecture seule indépendante; raccord au résultat commun après #835 |
| 4 | Importer les preuves Search Console et croiser les gaps avec l’état SEO/robots | #827 | Import JSON haché et adaptateur OAuth; endpoint de croisement sur observations du tenant; query/page, statut complet et robot autorisé requis, sinon needs_review |

## Map status: LOCAL SCOPE CLOSED — périmètre, ordre et exclusions sont décidés dans cette carte et dans la Wayfinder principale. GITHUB CONTRACT ALIGNMENT CLOSED — #626 et #827 suivent le contrat produit. DELIVERY IN PROGRESS — le code #835–#837 et le croisement initial #827 sont dans `master` via #839; leurs issues restent ouvertes. La configuration par organisation est soumise dans #907; la CI complète et le test PostgreSQL restent requis avant clôture de #827.

## Out of scope

- Score AEO/GEO, visibilité prédite, positions ou citations dans les réponses d'un assistant.
- Génération ou modification automatique de `llms.txt`.
- Aucune donnée GSC ni aucun constat qui dépend d’une exportation incomplète ou non vérifiée; #827 est dans le périmètre et consomme les preuves OAuth ou JSON hachées.
- Validation sémantique complète de Schema.org ou éligibilité aux résultats enrichis.
- Crawl multi-domaines illimité ou contournement de `robots.txt`.
