# Wayfinder Map — SEO technique et lisibilité IA (AEO)

> Label: `wayfinder:map` · Tracker: GitHub (`#626` parent, issues d'exécution liées ci-dessous)
> Source: `docs/strategy/PRD-holo-plateforme.md` §5.2 et §8.3, snapshot applicatif audité `master` @ `e59a6c7b` (#838). PR #839 @ `8c9d5802` porte la livraison candidate; vérification GitHub le 2026-12-13.

## Destination

Un domaine `seo` intégrable au cycle d'audit qui expose des preuves techniques reproductibles sur l'accès des robots IA et la découvrabilité des pages. La carte est fermée quand le périmètre, l'ordre d'exécution et les exclusions sont décidés. L'implémentation est décrite dans [`2026-12-11-seo-aeo-domain-design.md`](../superpowers/specs/2026-12-11-seo-aeo-domain-design.md) et suivie dans les issues GitHub.

## Notes

- Domaine: famille Visibilité, exigence F-VISD-4. Le terme AEO désigne ici la lisibilité mesurable d'un site pour les moteurs de réponse, pas sa position dans leurs réponses.
- Snapshot `master` vérifié: `e59a6c7b` (#838); il n'inclut pas encore la tranche SEO/AEO. La PR #839 (`8c9d5802`) branche robots IA, HEAD sitemap/pages auditées, HTML brut/rendu, JSON-LD, `llms.txt`, import JSON Search Console et le croisement initial #827 au résultat d'audit. Elle reste ouverte et non fusionnée.
- Briques utilisées: `rgaa-audit-lisibilite-ia`, `rgaa-collecteur-domaine`, `rgaa-spider` et le helper sitemap de `rgaa-orchestrator/src/sitemap_links.rs`; PR #839 les branche au cycle d'audit. L'import GSC est exposé par `POST /v1/research/search-console/import` (portée `compte:write`); `POST /v1/research/search-console/audits/:audit_id/cross-check` croise l'export exact avec l'audit persisté du même tenant (portée `audit:write`). Une clé unique utilisée sur les deux routes doit porter ces deux scopes; il est aussi possible d'utiliser une clé adaptée à chaque requête. Les routes conservent leurs contrôles de licence et le plafond de 8 Mio.
- Backlog: #626 reste l'issue parent ouverte. Le chemin technique de #827 est dans la PR #839: il croise l'export GSC haché avec les observations SEO persistées du même tenant. Seule une ligne query/page avec statut HTTP complet et preuve d'un robot autorisé peut confirmer un gap; query seul, preuve absente/incomplète ou robot inconnu reste à revoir. Les requêtes brutes restent en mémoire et les réponses n'exposent que leur hash. #827 reste toutefois incomplet: règles SEO TOML appliquées à l'exécution, offre/levier validés, et sélection/désactivation tenant-scoped ne sont pas raccordés au croisement. Les dépendances #746 et #742 sont fusionnées.
- Vérification GitHub du 2026-12-13 : #626, #827 et #835–#837 restent ouvertes. PR #839 est ouverte, sans revues formelles ni commentaires en ligne; Format, Clippy, Build & Test, navigateur E2E, Security audit et autres contrôles sont verts, mais « Windows catalogue reparse guard » est encore actif. Localement, les crates recherche/collecteur/API/orchestrateur passent 315 tests (8 ignorés) et Clippy. Ne fermer aucune issue avant revue et fusion.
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

## Map status: LOCAL SCOPE CLOSED — périmètre, ordre et exclusions sont décidés dans cette carte et dans la Wayfinder principale. GITHUB CONTRACT ALIGNMENT CLOSED — #626 et #827 suivent le contrat produit. DELIVERY IN PROGRESS — PR #839 contient #835–#837, sans fusion; le raccordement #827 est en cours dans le worktree et reste à vérifier avant de cocher ou fermer les issues.

## Out of scope

- Score AEO/GEO, visibilité prédite, positions ou citations dans les réponses d'un assistant.
- Génération ou modification automatique de `llms.txt`.
- Aucune donnée GSC ni aucun constat qui dépend d’une exportation incomplète ou non vérifiée; #827 est dans le périmètre et consomme les preuves OAuth ou JSON hachées.
- Validation sémantique complète de Schema.org ou éligibilité aux résultats enrichis.
- Crawl multi-domaines illimité ou contournement de `robots.txt`.
