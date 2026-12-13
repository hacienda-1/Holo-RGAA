# Wayfinder Map — SEO technique et lisibilité IA (AEO)

> Label: `wayfinder:map` · Tracker: GitHub (`#626` parent, issues d'exécution liées ci-dessous)
> Source: `docs/strategy/PRD-holo-plateforme.md` §5.2 et §8.3, snapshot applicatif audité `master` @ `a59ae10e` (#840). La tête distante de PR #839 est `31d331d5`; le worktree AEO contient des changements supplémentaires non encore publiés. État vérifié le 2026-12-13.

## Destination

Un domaine `seo` intégrable au cycle d'audit qui expose des preuves techniques reproductibles sur l'accès des robots IA et la découvrabilité des pages. La carte est fermée quand le périmètre, l'ordre d'exécution et les exclusions sont décidés. L'implémentation est décrite dans [`2026-12-11-seo-aeo-domain-design.md`](../superpowers/specs/2026-12-11-seo-aeo-domain-design.md) et suivie dans les issues GitHub.

## Notes

- Domaine: famille Visibilité, exigence F-VISD-4. Le terme AEO désigne ici la lisibilité mesurable d'un site pour les moteurs de réponse, pas sa position dans leurs réponses.
- Snapshot `master` vérifié: `a59ae10e` (#840); il n'inclut pas encore la tranche SEO/AEO. La tête distante de PR #839 (`31d331d5`) branche robots IA, HEAD sitemap/pages auditées, HTML brut/rendu, JSON-LD, `llms.txt`, import JSON Search Console et le croisement initial #827 au résultat d'audit. La PR reste ouverte et non fusionnée.
- Briques utilisées: `rgaa-audit-lisibilite-ia`, `rgaa-collecteur-domaine`, `rgaa-spider` et le helper sitemap de `rgaa-orchestrator/src/sitemap_links.rs`; PR #839 les branche au cycle d'audit. L'import GSC est exposé par `POST /v1/research/search-console/import`; `POST /v1/research/search-console/audits/:audit_id/cross-check` croise l'export exact avec l'audit persisté du même tenant, sous les mêmes couches d'authentification/licence et le plafond de 8 Mio.
- Backlog: #626 reste l'issue parent ouverte. Le worktree AEO ajoute localement une migration et des routes admin par organisation pour sauvegarder, valider et activer/désactiver une configuration AEO. Les règles TOML sont versionnées; l'activation exige une offre du catalogue et un levier portant les données de revue humaine. Le croisement GSC utilise cette configuration pour produire les opportunités. Ces changements n'étaient pas encore sur la tête distante de PR #839 au dernier contrôle. #827 reste ouverte jusqu'à revue, CI, fusion et validation avec les données de l'agence. L'absence de preuve SEO, une ligne query-only ou un robot interdit/inconnu reste à revoir; les requêtes brutes restent en mémoire et seules leurs empreintes sont exposées. Les dépendances #746 et #742 sont fusionnées.
- Vérification GitHub du 2026-12-13 : #626, #827 et #835–#837 restent ouvertes. PR #839 est ouverte; aucune revue formelle ni aucun commentaire en ligne n'est enregistré, et une revue Sonnet distante est toujours en attente. Sur `31d331d5`, les checks affichés sont verts sauf « Windows catalogue reparse guard », encore actif; ces checks ne couvrent pas le nouveau code local. Localement, `rgaa-api` passe 79 tests unitaires; le test PostgreSQL `research_db` compile mais n'a pas été exécuté ici faute de `DATABASE_URL`. Clippy et le formatage API passent après correction du lint. Ne fermer aucune issue avant revue, CI sur le nouveau commit, fusion et preuve d'exécution.
- État revérifié dans Orca le 2026-12-12: le worktree `SERP` est toujours sur `jamon8888/SERP` à `df50ba0a9fceef3efd8c91466f10e394328eef60`, avec des modifications locales non commitées dans Core, API/recherche, stockages, connecteurs, opportunités, rapport et plugins; trois crates non suivis sont présents (`rgaa-analysis-research`, `rgaa-benchmark`, `rgaa-skill-evaluator`). L'agent OpenCode de revue PRD est encore actif. Aucun de ces changements n'est compté comme livré sur `master` ni comme livraison AEO.
- #626, #827 et #835–#837 restent ouvertes; la PR #839 est non fusionnée. #835–#837 et la partie import/croisement de #827 sont implémentées dans la branche, mais pas livrées sur `master`. Les critères catalogue/règles et configuration tenant de #827 restent à développer/valider. La carte distingue `master`, la PR et les critères d'acceptation encore ouverts.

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

- [PRD plateforme v2.6](../strategy/PRD-holo-plateforme.md): F-VISD-4 actualisée; #626 suivie comme parent, #827 comme dépendance aval; observations SEO séparées des métriques RGAA. Le PRD précise l'ordre #835 → #836 → #837 et l'état de livraison ouvert.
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

## Map status: LOCAL SCOPE CLOSED — périmètre, ordre et exclusions sont décidés dans cette carte et dans la Wayfinder principale. GITHUB CONTRACT ALIGNMENT CLOSED — #626 et #827 suivent le contrat produit. DELIVERY IN PROGRESS — PR #839 contient #835–#837 et le croisement initial de #827, sans fusion. La configuration AEO par organisation est implémentée dans le worktree local, avec vérifications unitaires et compilation du test PostgreSQL; elle doit encore être revue, commise, validée sur CI distant et exercée avec des données d'agence avant de cocher ou fermer les issues.

## Out of scope

- Score AEO/GEO, visibilité prédite, positions ou citations dans les réponses d'un assistant.
- Génération ou modification automatique de `llms.txt`.
- Aucune donnée GSC ni aucun constat qui dépend d’une exportation incomplète ou non vérifiée; #827 est dans le périmètre et consomme les preuves OAuth ou JSON hachées.
- Validation sémantique complète de Schema.org ou éligibilité aux résultats enrichis.
- Crawl multi-domaines illimité ou contournement de `robots.txt`.
