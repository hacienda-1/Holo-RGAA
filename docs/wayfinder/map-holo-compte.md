# Wayfinder Map — PRD Holo Compte (agents de compte pour agences et ESN)

> Label: `wayfinder:map` · Tracker: local-markdown (le dépôt est public ; la carte porte des hypothèses de prix et de marché, comme `map-prd-unique-v3.1.md`)
> Source : `docs/strategy/PRD-holo-compte-agences-esn.md` et ses cinq volets d'analyse ; ADR 0004 (opportunités) et ADR 0008 (statut/périmètre RGESN, brouillon).

## Destination

Le PRD Holo Compte consigne les arbitrages produit pour J0/M1 (DC-1 à DC-12, hc-06 ; ADR 0004 acceptée) et les reports/gates. Q6 est différée : aucun connecteur Meta commercial avant vérification des conditions, au plus tard avant J2. Les validations juridiques Q8/Q9/Q13 et DC-6/DC-12 (hc-10), l'antériorité de « Annalysa » (hc-12) et le prototype hc-11 après hc-10 restent des prérequis d'exécution. Le périmètre J0/M1 est clos; les sujets J2/J3 restent parqués dans Not yet specified et la levée des gates reste suivie dans Frontier.

## Notes

- Domaine : extension de Holo-RGAA aux métiers des agences digitales et des ESN. Vocabulaire : `GLOSSARY.md`, section « Comptes clients des agences » (*Agence*, *Compte client*, *Prospect*, *Mandat*, *Actif*, *Contrôle*, *Catalogue*, *Opportunité*, *Levier*, *Brief de compte*, *Écart*, *Compte doré*).
- Le PRD Holo Compte **étend** le PRD Europe sans le modifier : R1–R7, D1–D9 et F-PLG-4 s'appliquent ; le pilote M1 (D5) reste prioritaire (hc-08 : socle commun seul avant M1). Le séquencement est arrêté dans prd-05, mais J0a reste conditionné aux portes M1 et à l'estimation réelle des tâches.
- Skills à consulter : `grilling` + `domain-modeling` (tickets HITL), `research` (tickets AFK), `prototype` (hc-11).
- Recherches en sources primaires uniquement ; aucune donnée de projet (chiffres, agences, comptes clients) dans les requêtes externes.
- Le dépôt est public : ne rien publier de financier non public sans accord explicite.

### Décisions de cadrage (prises au tracé)

- Tracker local-markdown, comme la carte du PRD unique v3.1.
- La contre-revue adversariale du PRD est faite avant la carte et intégrée en v1.1 ; elle n'est pas un ticket.
- Vocabulaire réglé au tracé : « constat » abandonné au profit de *verdict* / *décision de revue* ; « compte » seul évité au profit de *compte client* (collision avec le compte personnel du relecteur).

## Decisions so far

<!-- une ligne par ticket fermé : gist + lien -->

- [Réseau Obscura en HTTPS tiers](tickets/hc-01-research-obscura-reseau-https-tiers.md) : requêtes tierces remontées (9 hôtes tiers sur 10 de Chrome) mais 44 % seulement des URL de Chrome ; ni `securityDetails`, ni redirections, ni échec DNS / TLS ; octets décompressés. F-MES-1 faisable avec réserves ; certificat via le collecteur Domaine ; traceurs = minimum.
- [Dépendance DNS / TLS](tickets/hc-02-research-dependance-dns-tls.md) : `hickory-resolver` 0.26 (tokio seul, résolveur public explicite) ; certificat par reqwest 0.13 + rustls existants et `x509-cert` 0.3, lu même expiré ; garde `forbidden_domain` → `public_http_url` → `PublicResolver` ; piège `builder_with_provider`.
- [Paquet client desktop](tickets/hc-03-research-paquet-client-desktop.md) : `.mcpb` signé par plateforme pour Claude Desktop (seul moyen d'y apporter un MCP local) ; marketplace + `install.sh` pour Claude Code et Codex ; `install.sh` sans Windows ni vérification `.sha256`, clé BYOK en clair.
- [EAA, AI Act, CRA](tickets/hc-04-research-seuils-eaa-france.md) : EAA = loi 2023-171 + décret 2023-931, exemption si < 10 personnes et CA ou bilan ≤ 2 M€, contravention de 5e classe (les 50 000 € relèvent de l'art. 47-1 loi 2005-102) ; AI Act art. 50 en vigueur depuis le 2 août 2026, mention IA à la charge du fournisseur ; CRA hors champ pour sites et SaaS. Sous réserve juriste (hc-10).
- [Connecteurs et API tierces](tickets/hc-05-research-connecteurs-et-api-tierces.md) : MCP officiels pour GA4, HubSpot, Pipedrive, Salesforce, pas pour Search Console ni Meta ; appel direct des API en lecture seule, un OAuth par compte client ; vérification de l'app Google et limites d'usage des données ; Ad Library = données publiques, hors mandat.
- Disposition Q6 (Meta) : aucun connecteur commercial avant lecture et validation des conditions de l'Ad Library API; point à rouvrir avant tout connecteur J2. La recherche hc-05 a reçu un 403 et ne vaut pas validation juridique.
- [Arbitrage DC-1 à DC-9 et ADR 0004](tickets/hc-06-grilling-arbitrage-decisions-dc.md) : toutes retenues ou précisées ; entrée par la maintenance prouvée (EAA après D9) ; **instance gérée par agence** (Confort, OVHcloud UE) au lieu de l'auto-hébergement ; ajout de DC-10 (lieu des collectes), DC-11 (BYOK par défaut), DC-12 (sous-traitance, conservation) ; ADR 0004 acceptée ; Q10, Q11 tranchées. PRD v1.3.
- [Capacité et pilote M1](tickets/hc-08-grilling-capacite-et-pilote-m1.md) : socle commun seul avant M1 (F-INFRA-1, modèle de données de F-CTL-3 dans la page de revue, lanceur d'évaluation + F-EVAL-2) ; aucune date pour J0a / J0b, suspendus à prd-05 ; F-MES-1, F-CAR-3, F-AUD-4 à J1 ; aucun recrutement avant la porte de J0b. Le modèle de page de revue existe, mais le code courant reste une démonstration à soumission désactivée. PRD v1.4.
- [Revue des contrôles hors RGAA](tickets/hc-07-grilling-revue-des-controles.md) : décision produit = une seule page de revue (celle de M1) à trois files ; tout membre authentifié relecteur ; termes *Approbation* et *Impact métier* ; report des décisions à preuve et version inchangées ; même signature pour tout. Snapshot applicatif audité `master` @ `430801a9` : l'API de décision signée est présente, mais la page reste factice/inutilisable; l'authentification générique ne distingue pas une action humaine d'un appel agent, et le hook `PreToolUse` de revue est absent. `master` @ `e59a6c7b` ne change que le script smoke MCP (#838). Les portes P0 #572/#573 restent ouvertes; la décision est intégrée depuis PRD v1.5; porte d'implémentation encore ouverte.
- Rappel du porteur (hors ticket) : **suite de plugins MCP pour tous les domaines** ; un plugin par domaine utilisable seul + un plugin Compte ; un seul moteur MCP à outils groupés par domaine ([ADR 0005](../adr/0005-un-moteur-des-plugins-de-domaine.md)) ; feuille de route en plugins par jalon ; une `Feature` par plugin, grille en hc-09. PRD v1.6.
- Demande du porteur (hors ticket) : **les plugins sont évalués par NVIDIA SkillEvaluator** ([ADR 0006](../adr/0006-skillevaluator-evalue-les-plugins.md)) : Tier 1 en CI dès le socle commun (F-EVAL-5), Tier 2 sur le catalogue de la suite, Tier 3 sur des tâches tirées des comptes dorés ; les sorties du moteur restent évaluées par les comptes dorés. Mesure sans clé : plugins existants chargés par les 7 agents, qualité 86–93/100. PRD v1.7.
- [Offre, prix et nom](tickets/hc-09-grilling-offre-prix-et-nom.md) : vente en paliers, tous plugins inclus, unité = *compte client suivi* (passage dans le mois) ; montants après F-EVAL-3 ; Confort par défaut, Souveraine sur devis ; palier gratuit local sans plugin Compte ; paliers hors IA ; veille revendue facturée à l'agence ; nom **Annalysa** (antériorité : hc-12). PRD v1.8.

## Frontier

Ouverts et sans blocage : [mandat et RGPD](tickets/hc-10-task-mandat-et-rgpd.md) (juriste ; inclut la confirmation de hc-04 et les points de DC-6 et DC-12) · [antériorité du nom Annalysa](tickets/hc-12-research-anteriorite-nom-annalysa.md) (recherche publique faite : sociétés et paquets sans conflit, `annalysa.com` pris ; **reste les registres de marques**, à faire par un humain)

Bloqués : [prototype du brief de compte](tickets/hc-11-prototype-brief-de-compte.md) (hc-10)

Q6 (Meta) est donc une disposition différée et non une capacité disponible : intégrations/juridique vérifient les conditions avant tout connecteur J2.

## Not yet specified

- Calibration des contrôles Assistés hors RGAA (familles de preuve à définir).
- Abstraction des référentiels en données (identifiants qualifiés, périmètres hors enum) : prévue en J2, sans spécification.
- RGESN : [ADR 0008](../adr/0008-statut-et-perimetre-du-rgesn.md) et [#610](https://github.com/hacienda-1/Holo-RGAA/issues/610) restent ouverts, décision humaine requise avant toute référence ou numéro de critère. #611 (seuils performance) et #612 (référentiel RGESN en données) restent ouverts; #608 capture réseau est fermée, #609 identifiants qualifiés reste ouverte.
- Place de marché de skills et sidecars écrits par les agences (J3).

## Map status: J0/M1 SCOPE CLOSED — décisions et dispositions pour ce périmètre enregistrées. VALIDATION OPEN — hc-10 (juridique), hc-12 (marque) et hc-11 (prototype après hc-10) restent des gates; le connecteur Meta et les autres sujets J2/J3 sont différés.

## Out of scope

- Écriture du code de J0 : exécution après la carte.
- Modifications du pilote M1 et du PRD Europe.
- Analytics des réseaux sociaux, pilotage de campagnes, base de leads technographique (non-objectifs du PRD).
