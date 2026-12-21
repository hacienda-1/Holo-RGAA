# Wayfinder Map — feuille de route globale Holo-RGAA

Statut : carte de convergence basée sur l’analyse du repository, du pipeline multi-audit, de la surface MCP, des domaines RGAA/SEO/AEO/RGESN/EAA et de l’état opérationnel Basemind.

## Destination

Obtenir une plateforme d’audit multi-domaines dont les résultats sont exécutables, traçables et honnêtes : aucune déclaration de conformité ne doit dépasser la couverture réelle, les preuves doivent rester rattachées au bon domaine/compte, et l’agent doit disposer d’un contrat MCP limité et stable.

## Décisions Wayfinder

1. La conformité RGAA reste le domaine de référence et conserve ses gates de couverture, ses critères transverses et sa revue humaine.
2. Un batch d’URLs n’est pas automatiquement une conformité de domaine : il doit exposer sa couverture, ses exclusions, ses erreurs et son niveau d’échantillonnage.
3. SEO/AEO/GEO, RGESN, EAA, sécurité, performance et contenu restent des observations distinctes ; elles ne gonflent jamais le taux RGAA.
4. Les résultats multi-domaines doivent porter l’organisation, le compte, l’actif, la campagne et la provenance de chaque preuve.
5. MCP expose des workflows métier et des profils, pas tous les détails internes ni les alias historiques.
6. Les décisions juridiques EAA et les verdicts humains restent hors du chemin autonome de l’agent.
7. Les limites Basemind/disque sont traitées comme une exigence d’exploitation : l’index doit rester reconstructible et le disque ne doit pas atteindre un seuil qui bloque les builds ou la GC.

## Priorisation

### P0 — confiance et exécution

- Couverture et précédence RGAA : cartes #180, #183, #247, #500.
- Fiabilité production/crawl/batch : cartes #33 et #42.
- Convergence MCP : #1034–#1036.
- Nouvelle tâche : agrégation de campagne, complétude et rapport multi-audit.

### P1 — domaines et parcours métier

- SEO/AEO/GEO : carte #626, comparaison #942, livraison #835–#837.
- EAA : carte #171, décision juridique #811 et implémentations #815–#820.
- RGESN et contexte agence : #996, #1003, #1030.
- RGAA humain/assisté : #330, #563, #565.
- MCP profils, batch et lectures : #1037–#1039.
- Nouvelle tâche : contrat commun de provenance et de couverture inter-domaines.

### P2 — industrialisation

- Séparation comptes/connecteurs et registre MCP : #1040.
- Remédiation, design system, contenu et performance : rattachement aux parcours #490, #829, #1003 ; créer un ticket dédié uniquement si aucun ticket existant ne couvre l’acceptation.
- Mémoire/RAG et évaluation des skills : à rattacher à #180/#183 après mesure.
- Nouvelle tâche : garde-fous opérationnels Basemind, cache et espace disque.

## Matrice des domaines

| Domaine | État | Décision | Référence principale |
|---|---|---|---|
| RGAA | socle avancé, couverture encore partielle | ne jamais déclarer au-delà des critères prouvés | #180, #183, #247, #500 |
| Multi-audit | exécution batch présente, consolidation incomplète | produire une campagne globale explicite et incomplète si nécessaire | nouvelle tâche P0, #33, #42, #1038 |
| MCP | surface trop large, alias nombreux | profils + noms canoniques + workflows | #1034–#1040 |
| SEO | contrôles déterministes présents | conserver observations séparées et versionnées | #626, #835–#837 |
| AEO/GEO | contrôles techniques présents | ajouter mesure de visibilité réelle ultérieurement | #942, #944 |
| RGESN | référentiel et collecte présents | renforcer les preuves et leur provenance | #996, #1003, #1030 |
| EAA | dossier et gates présents, mapping/juridique incomplets | bloquer toute conclusion juridique non validée | #171, #811, #815–#820 |
| Sécurité | protections réseau et auth présentes | compléter tests d’intrusion et contrats d’isolation | #1003, tickets sécurité existants |
| Performance | collecte PSI/CrUX et audit présents | ajouter benchmarks et coûts de campagne | #1003 |
| Contenu/IA | plugins présents, validation factuelle incomplète | observations explicites, pas de score fabriqué | #829, #996 |
| Remédiation/design system | adapters et propositions présents | consolider par composant et campagne | #490, #1003 |
| Basemind/disque | index réparé, disque à 96 % | seuils, GC et alertes opérationnels | nouvelle tâche P2 |

## Nouvelles issues à créer

- P0 : campagne multi-audit, agrégation, couverture et rapport global.
- P1 : contrat commun de provenance/couverture pour tous les domaines.
- P2 : garde-fous Basemind, caches et espace disque.

## Critères de sortie de la carte

- chaque domaine a une carte ou une issue propriétaire ;
- chaque nouvelle issue indique ses dépendances et son hors périmètre ;
- les scores RGAA, SEO, AEO, RGESN et EAA ne sont pas mélangés ;
- une campagne multi-audit explique exactement ce qui a été testé et ce qui ne l’a pas été ;
- les profils MCP empêchent l’exposition inutile d’outils sensibles ;
- les contraintes d’exploitation sont documentées et testées.

