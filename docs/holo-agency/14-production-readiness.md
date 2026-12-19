# Préparation à une sortie en production

État vérifié dans le dépôt le 19 décembre 2026. Cette revue concerne l'offre Holo Agency acceptée pendant le cadrage, avec Claude Desktop Chat, Claude Code et Codex, le portefeuille Compte, le RGAA assisté, le RGESN et SEO/AEO/GEO. « Production » signifie qu'une agence partenaire peut installer, auditer, retrouver ses preuves, faire revoir les résultats, remettre un livrable et suivre le client sans passage manuel non documenté. Les constats ci-dessous décrivent le code actuel. Une capacité planifiée n'est pas comptée comme livrée.

## Verdict

Le moteur fournit déjà un parcours RGAA assisté, référencé par la carte critique [#500](https://github.com/hacienda-1/Holo-RGAA/issues/500), un référentiel RGESN avec mesures partielles, un évaluateur SEO/AEO/GEO, le stockage local ou d'instance des audits et une API de comptes. Le RGAA est le premier domaine profond du run global : son adaptateur [#1011](https://github.com/hacienda-1/Holo-RGAA/issues/1011) doit persister les 106 critères, le plan Obscura/Chrome/Holo, les findings et les preuves dans #1008 avant les collectes #1009 et #1010. **La sortie du produit agence complet reste bloquée** par cette chaîne, la distribution, la liaison compte-preuve et la recette réelle. Une préversion accompagnée sur RGAA seul est possible après vérification d'installation et d'audit sur un site de démonstration.

## Conditions bloquantes pour la sortie promise

| ID | Écart observé | Preuve dans le dépôt | Condition de fermeture |
|---|---|---|---|
| P0-1 | L'installateur standard Claude Code installe `rgaa-accessibility`, donc le nouveau plugin Holo Agency et ses commandes ne sont pas installés. L'installateur PowerShell fait également l'installation historique. | `install.sh` définit `CLAUDE_PLUGIN_ID` et l'installe dans `install_claude_code`. `rgaa-rs/install.ps1` installe le plugin accessibilité. | Tester une installation vierge par les deux installateurs et voir `holo-agency`, ses dépendances et ses trois commandes, ou publier un parcours d'installation officiel distinct et testé. |
| P0-2 | La release ne construit ni ne publie les `.mcpb` Claude Desktop. Elle ne construit pas la cible macOS Intel demandée par le packager. | `.github/workflows/release.yml` ne lance pas `scripts/pack-mcpb.py` et sa matrice contient macOS arm64 seulement. `scripts/pack-mcpb.py` attend aussi `x86_64-apple-darwin`. | La release produit une extension pour chaque plateforme annoncée, publie empreintes et instructions, puis une installation réelle confirme le chargement de `rgaa-mcp`. Réduire officiellement la liste de plateformes si une cible n'est pas livrée. |
| P0-3 | Le passage commercial n'est pas lié aux audits vérifiés. `compte_brief` reçoit passages et empreintes de l'appelant sans vérifier leurs bundles. Un résumé de conversation sert encore de passage entre hôtes. | `rgaa-rs/plugins/rgaa-compte/README.md` décrit la limite F-ASN-3 (#622). `docs/holo-agency/04-plugin-architecture.md` décrit le passage manuel. | Une opportunité et un livrable client retrouvent compte, actif, audit et preuve persistés. Un test refuse une empreinte étrangère ou absente et une reprise Desktop vers Codex relit le même audit. |
| P0-4 | Les parcours RGESN et SEO/AEO/GEO ne collectent pas encore leurs entrées depuis une URL dans le plugin agence. RGESN attend `capture_json`. SEO attend `snapshot`. | `rgaa-rs/crates/rgaa-mcp/src/tools/rgesn.rs` et `tools/seo.rs` définissent ces entrées. Les skills `audit-rgesn` et `audit-seo-geo` demandent que l'utilisateur les fournisse. Tickets #1008, #1009 et #1010 séparent le noyau et les collectes. | Fermer #1008, puis #1009 et #1010, avant l'intégration #1000. Sur un site de démonstration, chaque parcours collecte ou importe son entrée de façon vérifiable et expose les sections non évaluées. Aucun score global RGESN ni SEO n'est inventé. |
| P0-5 | Le suivi mensuel soumet les URL de chaque compte au batch sans son `compte_id`. La réponse ne peut donc pas relier ce batch au compte traité. | `deploy/veille-agence.sh` envoie uniquement `{urls}`. `rgaa-rs/crates/rgaa-api/src/batch.rs` accepte `compte_id` dans `CreateBatchRequest` et l'enregistre. | Un test avec deux comptes aux URL distinctes prouve que chaque batch, audit et écart reste rattaché au bon compte après exécution et redémarrage. |
| P0-6 | La recette produit convenue n'a pas été exécutée sur les hôtes visés. Les contrats vérifient fichiers et manifestes, sans installation Desktop réelle, audit inter-hôtes ou rapport agence complet. | `rgaa-rs/plugins/rgaa-codex/tests/plugin-contract.sh`, `rgaa-rs/plugins/rgaa-consultant/tests/plugin-contract.sh`, `docs/mcpb.md` et `docs/holo-agency/09-mvp-and-acceptance.md`. | Exécuter la recette du [MVP](09-mvp-and-acceptance.md) avec sorties réelles, identifiants et preuves conservés dans Desktop Chat et un hôte de code. Vérifier installation et passage des preuves dans l'autre hôte de code. |
| P0-7 | Le catalogue Google et la bibliothèque OAuth existent, mais aucune route API ni outil MCP ne permet à une agence de consentir puis d'associer Search Console ou GA4 à un compte. Les données de contexte client restent donc à fournir manuellement. | `rgaa-rs/crates/rgaa-connecteurs/connecteurs.toml`, `src/oauth.rs` et absence d'appel de `Connecteurs::new` hors tests. Voir [carte France](15-connectors-france.md). | Connecter et révoquer un compte de démonstration, collecter une période en lecture seule, attribuer les données au bon actif et prouver l'isolation entre deux comptes. Cette condition bloque l'offre de contexte connecté, pas une préversion RGAA locale. |

## Conditions de qualité et d'exploitation

| ID | Écart observé | Condition de fermeture |
|---|---|---|
| P1-1 | La CI ne valide pas `rgaa-rs/plugins/holo-agency` et n'exécute pas `scripts/test-pack-mcpb.sh`. | Ajouter validation stricte Claude, contrat des skills agence et packager au pipeline. Garder le contrat Codex existant. |
| P1-2 | Windows dispose d'une archive et d'un installateur PowerShell séparé, mais `install.sh` refuse Windows. Le parcours utilisateur reste à tester de bout en bout. | Documenter une seule voie Windows prise en charge et la vérifier sur une machine vierge. |
| P1-3 | Le paquet `.mcpb` est non signé et les installations Windows et macOS n'ont pas de recette manuelle validée dans `docs/mcpb.md`. | Définir la distribution et l'intégrité attendues, puis vérifier installation, mise à jour et retour arrière sur les cibles publiées. |
| P1-4 | Le MCP HTTP emploie un secret partagé, sans identité par appelant. Les rôles du plugin sont des instructions, pas des droits serveur individuels. | Avant une offre hébergée multi-utilisateur, authentifier chaque personne et contrôler compte, action et approbation côté serveur. Voir `docs/plugin-integration.md` section Authentification. |
| P1-5 | Le nom Codex publié reste `rgaa-accessibility-codex`. Les skills agence y sont présents mais peu découvrables. | Choisir le nom et la fiche commerciale, mettre à jour marketplace, manifest, documentation et test de contrat ensemble. |
| P1-6 | Il manque un diagnostic de préparation qui vérifie binaire, Obscura, licence, stockage, Compte, capture et accès Google sans lancer un audit payant. | Une commande de diagnostic affiche les fonctions prêtes et les raisons d'indisponibilité, puis un test couvre les états principaux. |
| P1-7 | `MagasinJetons` garde les jetons Google dans des fichiers locaux privés. Ce stockage ne définit pas la garde des secrets, la révocation et l'isolation d'une instance partagée. | Définir un stockage de secrets par compte et organisation, tester révocation et séparation des accès avant d'activer la collecte planifiée multi-utilisateur. |

## Vérifications déjà présentes

- `install.sh` vérifie maintenant l'empreinte SHA-256 de l'archive téléchargée. L'ancienne note `docs/wayfinder/research/hc-03-paquet-client-desktop.md` décrit un état antérieur sur ce point.
- `rgaa-mcp` utilise un stockage local par défaut ou un stockage d'instance quand `RGAA_STORAGE_MODE=instance`. Une configuration d'instance invalide ne retombe pas silencieusement sur le stockage local. La réponse `audit_url` indique `stored: false` et l'erreur si la sauvegarde échoue.
- Les tests du MCP autorisent `seo.evaluate` et `seo.list_controls` au palier Free. `seo.collect_performance` utilise la fonctionnalité de licence `Seo` et une clé Google. Les anciennes mentions `Research` ont été corrigées dans `rgaa-rs/docs/mcp/README.md`, `rgaa-rs/docs/seo/README.md` et les deux skills SEO/GEO.
- Les contrats locaux des plugins Claude et Codex passent. Cette validation de forme ne couvre pas les permissions et les sessions des hôtes.
- `scripts/test-pack-mcpb.sh` échouait parce qu'il attendait la version `0.1.0` alors que `rgaa-mcp` est en `0.2.0`. Le test lit maintenant la version du crate et passe. Il reste à l'ajouter en CI et à empaqueter les vrais binaires en release.

## Ordre de vérification recommandé

1. Stabiliser la distribution avec P0-1 et P0-2, puis P1-1. Installer depuis les mêmes artefacts que ceux remis aux agences.
2. Faire un audit RGAA assisté de démonstration dans chaque hôte, avec sauvegarde confirmée et revue humaine. Conserver les sorties et les limites.
3. Résoudre P0-3 et P0-5 pour que le portefeuille et la veille utilisent réellement les preuves du bon compte.
4. Résoudre P0-4, puis exécuter le même scénario sur RGESN et SEO/AEO/GEO. Indiquer les contrôles mesurés et non évalués.
5. Exécuter P0-6 sur les plateformes annoncées. Mesurer installation, durée, échecs, consommation et reprise après interruption.
6. Fermer les conditions P1 avant une distribution large ou un espace multi-utilisateur selon le modèle de lancement choisi.

## Contrat de production accepté après revue des plugins de référence

Le premier lancement est **local et mono-agence**. Le moteur MCP tourne sur le poste de l'agence et le portefeuille Compte reste le service distant de l'agence. Chaque opération exige un `compte_id`; l'identité par personne, le SSO et le service multi-utilisateur sont reportés à une version hébergée.

Le périmètre annoncé est Claude Code, Codex et Claude Desktop sur Windows et macOS Apple Silicon. macOS Intel ne sera annoncé qu'après un binaire réellement construit et une installation sur machine vierge. Les connecteurs de production sont Holo Compte, dépôt Git, Search Console, GA4 ou Matomo, fichiers choisis et PSI/CrUX. Les CMS, CRM, ticketing, email et DNS privés restent des pilotes read-only.

Les jetons OAuth et clés d'agence doivent utiliser le magasin de secrets du système d'exploitation, avec un repli local chiffré et contrôlé par permissions. Les connexions sont désactivées par défaut et exigent un consentement persistant par compte client et actif. Une révocation bloque toute collecte future. Les écritures, envois et publications demandent une approbation distincte.

Le plugin doit fournir un doctor local sans audit payant, des skills français modulaires, des rapports JSON/Markdown/HTML datés, un bundle de preuves haché, une commande de contrôle d'intégrité et une ledger de revue humaine. Il n'installe pas de hook réseau ou de commit par défaut et n'envoie aucune télémétrie. Les échecs transitoires sont réessayés avec bornes; les résultats partiels, erreurs et provenance sont conservés et les batches doivent pouvoir reprendre.

Ces choix reprennent les patterns vérifiés dans [Claude SEO](https://github.com/AgriciDaniel/claude-seo) (doctor, setup, skills modulaires et rapports), [OpenSEO](https://github.com/every-app/open-seo) (MCP + skills et self-hosting), [Green Claude](https://github.com/Institut-du-Numerique-Responsable/green-claude) (français, audits locaux déterministes et hooks optionnels) et [ultra11y](https://github.com/SocialGouv-OpenSource/ultra11y) (preuves datées, revue humaine, rapports contrôlables et contrats multi-agents). Ces projets inspirent la surface du plugin; ils ne remplacent ni les mesures RGAA du moteur ni le modèle de preuve Holo.

## Évaluation du plugin par NVIDIA SkillEvaluator

Le dépôt possède déjà un workflow SkillEvaluator Tier 1 épinglé, mais sa liste de chemins doit inclure `rgaa-rs/plugins/holo-agency/skills` avant la publication du plugin agence. La fermeture de cette condition doit conserver le mode strict, le seuil de qualité et le contrôle de compatibilité Claude Code/Codex.

Le gate de sortie est le suivant : Tier 1 sans données client et sans clé de modèle sur chaque modification de skill; Tier 2 sur le catalogue de skills Holo pour détecter les recouvrements; puis Tier 3, non bloquant au début, sur des tâches de comptes dorés fictifs pour mesurer l'apport du plugin avec et sans skill. Les rapports et jeux d'évaluation restent dans le dépôt; aucune donnée de compte client ne peut entrer dans SkillEvaluator. Enregistrer la version ou le commit SkillEvaluator utilisé et relire l'épingle lors d'une mise à jour.

## Tickets de fermeture du contrat complet

Le contrat global et son intégration RGAA sont suivis par [#500](https://github.com/hacienda-1/Holo-RGAA/issues/500), [#1008](https://github.com/hacienda-1/Holo-RGAA/issues/1008) et [#1011](https://github.com/hacienda-1/Holo-RGAA/issues/1011), puis par les collectes [#1009](https://github.com/hacienda-1/Holo-RGAA/issues/1009) et [#1010](https://github.com/hacienda-1/Holo-RGAA/issues/1010). Les exigences complémentaires sont [#1004](https://github.com/hacienda-1/Holo-RGAA/issues/1004) (identité hébergée, P1 hors release locale), [#1005](https://github.com/hacienda-1/Holo-RGAA/issues/1005) (SkillEvaluator), [#1006](https://github.com/hacienda-1/Holo-RGAA/issues/1006) (reprise, purge, rollback et santé) et [#1007](https://github.com/hacienda-1/Holo-RGAA/issues/1007) (empreintes et intégrité). Aucune ligne de production ne doit être déclarée fermée tant que ses critères et dépendances ne sont pas satisfaits.
