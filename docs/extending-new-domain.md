# Ajouter un domaine d'audit : collecteur → auditeur

Pourquoi un seul moteur avec des groupes de domaine, et pas un serveur par domaine :
[ADR 0005](adr/0005-un-moteur-des-plugins-de-domaine.md). Cette page dit **comment** on ajoute un domaine,
d'après le code actuel. Implémentation de référence : `rgaa-rs/crates/rgaa-audit-securite` (lue sur
`rgaa-collecteur-domaine`).

## 1. Collecteur : il lit, il ne juge pas

Crate `rgaa-collecteur-<source>` (existants : `rgaa-collecteur-domaine` pour DNS, certificat, en-têtes, robots ;
`rgaa-collecteur-depot` pour un dépôt de code). Règles :

- aucun verdict : il rend une preuve, réutilisable par plusieurs auditeurs (`rgaa-collecteur-domaine` sert la
  sécurité, la délivrabilité, l'obsolescence et la lisibilité IA) ;
- chaque lecture est un `Lecture<T>` : `Lue(T)`, `NonApplicable` ou `Echec(raison)`. Une lecture qui échoue est
  consignée dans la preuve, elle n'interrompt pas la collecte ; seule une URL refusée ou un défaut interne rend une
  erreur, avant tout accès réseau ;
- la sortie est hachée : `Collecte { preuve, sha256, collectee_le }`, la date restant hors empreinte.

Avant d'écrire un collecteur, regardez si un existant lit déjà la source : on étend sa `Preuve` plutôt que d'en
créer un second.

## 2. Auditeur : il juge, sans réseau

Crate `rgaa-audit-<domaine>`, une unit struct (`AuditeurSecurite`) dont `auditer(&Referentiel, &Collecte)` :

- ne fait **aucune requête** ; tout ce qu'il juge vient de la collecte ;
- refuse une collecte dont `preuve.sha256()` ne redonne pas `sha256` (`ErreurAudit::Empreinte`) ;
- rend un verdict par contrôle, dans l'ordre du référentiel, avec le statut (`rgaa_core::CriterionStatus`), le
  constat, les chaînes lues telles quelles (`observe`) et l'empreinte de la collecte ;
- traduit `NonApplicable` en `NotApplicable` et `Echec` en `NeedsReview` (« non observé : … ») : ce qui n'a pas été
  vu n'est jamais conforme ni non conforme.

## 3. Contrôles déclarés en TOML

`controles.toml` à la racine de la crate, embarqué par `include_str!` (`Referentiel::integre()`), et chargeable
depuis un autre fichier (`Referentiel::charger`) pour qu'une agence fixe ses seuils.

```toml
schema_version = 1

[[controles]]
id = "secu.hsts"          # préfixé par le domaine, unique
regle = "hsts"            # choisit le calcul (variante d'enum, kebab-case)
source = "RFC 6797 §6.1 ; …"  # obligatoire : d'où vient la règle
capture = "http"          # partie de la collecte lue
automatisation = "automatique"
max_age_min = 31536000    # seuil propre à la règle ; absent → « à revoir »
```

Côté Rust, `regle` est le tag serde d'un enum (`#[serde(tag = "regle", rename_all = "kebab-case")]`) dont chaque
variante porte ses seuils, et `Controle` l'aplatit (`#[serde(flatten)]`). `charger` refuse un `schema_version`
inconnu, un identifiant non préfixé ou répété, et une source vide. Ajouter un contrôle = une ligne `[[controles]]`
et, si le calcul est nouveau, une variante et sa fonction.

## 4. Fixtures opposées

`tests/controles.rs` construit des collectes à la main (aucun réseau) et vérifie, pour chaque contrôle, au moins un
cas conforme et un cas non conforme. S'y ajoutent trois tests transverses à reprendre tels quels :

- `ce_qui_n_est_pas_observe_reste_a_revoir` ;
- `collecte_alteree_refusee` (empreinte) ;
- `referentiel_sans_source_ou_en_double_refuse`.

## 5. Brancher le domaine

`rgaa-orchestrator/src/merge.rs` ne fusionne que les candidats d'un **critère RGAA** (`CriterionResult`) : un domaine
n'y passe pas. Deux chemins existent :

- **dans l'audit** : convertir les verdicts en `rgaa_core::DomainObservation` et les ajouter à
  `domain_observations` du résultat, comme le fait `seo_robots_collecte` dans `rgaa-orchestrator/src/pipeline.rs`
  pour `rgaa-audit-lisibilite-ia`. `AuditDomain` (`rgaa-core/src/types.rs`) ne connaît que `A11y` et `Seo` : un
  nouveau domaine y ajoute sa variante ;
- **comme outil MCP** : un outil du groupe du domaine dans `rgaa-mcp` (exemples : `a11y.rgesn_audit` sur
  `rgaa-audit-rgesn`, et `rgaa-audit-performance`), déclaré dans `rgaa-mcp/src/registry.rs`. La référence publiée
  `docs/reference/mcp-tool-registry.md` est générée : le test `generated_registry_matches_published_reference`
  échoue tant qu'elle n'est pas régénérée.

Le plugin agent du domaine (skills, commandes, activation du groupe) ne contient aucune logique métier (ADR 0005).

## État actuel des auditeurs

| Crate | Lit | Branchée sur |
|---|---|---|
| `rgaa-audit-lisibilite-ia` | `rgaa-collecteur-domaine` (robots) | orchestrateur (`domain_observations`), `rgaa-api`, recherche |
| `rgaa-audit-rgesn` | capture Obscura, configuration | MCP `a11y.rgesn_audit`, CLI |
| `rgaa-audit-performance` | capture réseau Obscura | MCP, CLI |
| `rgaa-audit-contenu` | pages (`rgaa-analysis-text`) | recherche (`rgaa-research`) |
| `rgaa-audit-securite` | `rgaa-collecteur-domaine` | aucune surface produit encore |
| `rgaa-audit-delivrabilite` | `rgaa-collecteur-domaine` (SPF, DMARC, MX) | aucune surface produit encore |
| `rgaa-audit-obsolescence` | collecteurs domaine et dépôt | aucune surface produit encore |
| `rgaa-audit-traceurs` | capture réseau Obscura | aucune surface produit encore |
| `rgaa-audit-assistants-ia`, `rgaa-audit-design-system` | — | aucune surface produit encore |

Tous ont un `controles.toml`, mais seuls `rgaa-audit-securite`, `rgaa-audit-obsolescence` et
`rgaa-audit-assistants-ia` exposent `Referentiel::charger` pour des seuils d'agence : pour un nouveau domaine,
suivez `rgaa-audit-securite`.
