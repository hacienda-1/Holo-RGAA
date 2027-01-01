# #39 — Topologie de production et porte de soak

## Inventaire de `origin/master`

- [docs/obscura-substrate.md](../../obscura-substrate.md) fixe Obscura 0.2.4 et documente les vérifications SHA/version dans l’installateur, CI et Rust. Il décrit `OBSCURA_WORKERS`, `OBSCURA_V8_FLAGS`, les délais, `OBSCURA_VERBOSE`/`RUST_LOG` et le binding loopback.
- [deploy/obscura.service](../../../deploy/obscura.service) est un exemple systemd avec `MemoryHigh=3G`, `MemoryMax=4G`, `CPUWeight=100`, redémarrage et délais. Ce sont des valeurs d’exemple, pas un budget validé pour une production donnée.
- La PR mergée [#1305](https://github.com/hacienda-1/Holo-RGAA/pull/1305) ajoute `RGAA_AUDIT_TIMEOUT_SECS` (défaut 1 800 s par audit de lot). Le commentaire de revue qualifie le contrat de provisoire en attente de #38.
- Le ticket [#37](https://github.com/hacienda-1/Holo-RGAA/issues/37) verrouille 1 000 audits, environ 8 audits simultanés et un worker Obscura par CPU. Il ne fixe pas de budget global de durée ou de mémoire.

## Checklist de déploiement

- [ ] Relever CPU/RAM cgroup réellement alloués à chaque processus Obscura. Pour un service standalone, régler `--workers` à un worker par CPU; pour le mode pont, appliquer la répartition documentée de `OBSCURA_WORKERS` entre bridges.
- [ ] Laisser le heap V8 sur son défaut tant qu’un budget hôte n’est pas approuvé. Si `OBSCURA_V8_FLAGS` est fixé, garder la valeur et le budget mémoire ensemble dans la décision d’exploitation.
- [ ] Garder les limites systemd (`MemoryHigh`, `MemoryMax`, `CPUWeight`) sous contrôle de déploiement. Les chiffres du fichier exemple ne constituent pas une validation de capacité.
- [ ] Garder Obscura sur loopback. Si un accès distant est nécessaire, placer un proxy authentifié devant le WebSocket CDP; vérifier l’upgrade `Upgrade`/`Connection` et choisir des délais compatibles avec la durée de navigation et le contrat de timeout. Le fournisseur et les valeurs du proxy restent une décision opérateur.
- [ ] Vérifier le pin et le SHA Obscura lors de l’installation et dans CI; conserver la version réellement testée dans le rapport de soak.
- [ ] Activer une journalisation exploitable (`RUST_LOG`; `OBSCURA_VERBOSE=1` pour un processus lancé par le pont) et conserver les erreurs d’audit avec leur URL/identifiant de lot sans exposer de secret.

## Porte de soak

Le gabarit est [n39-soak-report.json](n39-soak-report.json). Le contrôle local, sans service externe, s’exécute avec:

```bash
python3 scripts/validate-prod-soak.py docs/wayfinder/artifacts/n39-soak-report.json
```

Charge attendue: 1 000 audits au total, 8 configurés et observés simultanément, et un worker Obscura par CPU, avec le minimum de 2 workers utilisé par le pont sur un hôte à un CPU, conformément à #37 et à `docs/obscura-substrate.md`. Le rapport doit compter exactement 1 000 audits démarrés et terminés, aucune erreur d’exécution, relever la version Obscura, la durée totale et le pic RSS, puis fournir des budgets approuvés et leur référence/auteur. Le script rend `passed` uniquement si chaque exigence est renseignée et satisfaite; charge ou version divergente et exécution incomplète = `non_evalue`; preuve ou budget manquant = `needs_review`; erreur d’exécution ou budget dépassé = `failed`.

Les limites globales de durée et de mémoire restent nulles dans le gabarit: aucun propriétaire ne les a décidées dans #37/#38. Le délai de 1 800 s de #1305 est une limite par audit, pas une cible de durée pour 1 000 audits.

Un essai réel doit fixer le pin, le nombre de CPU/RAM disponibles, le corpus autorisé et le proxy avant le départ; archiver le rapport et les logs sans secret. Les sites réels, le corpus représentatif, les clés API et la capacité de runner sont hors du contrôle de ce dépôt. Tant qu’un rapport n’est pas produit sur l’infrastructure cible et que les budgets ne sont pas approuvés, la conclusion reste `needs_review`, jamais conforme.
