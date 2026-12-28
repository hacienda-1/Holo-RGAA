# Plugins d'agences — catalogue versionné (J3, issue #738)

Une agence publie un plugin (skills + sidecars) en l'ajoutant à ce catalogue par une PR.
Pas de place de marché en ligne : le catalogue est le fichier versionné [`catalogue.json`](catalogue.json),
et la CI en est la porte ([ADR 0006](../docs/adr/0006-skillevaluator-evalue-les-plugins.md)).

## Structure d'un plugin

```
agency-plugins/<id>/
  .claude-plugin/plugin.json   # manifeste : name = <id>, version, author.name = l'agence, license
  skills/<skill>/SKILL.md      # au moins une skill
  sidecars/<sidecar>/sidecar.toml  # facultatif : contrat sidecar existant (P-00 §7 bis, #417)
```

Le dossier `sidecars/` se dépose tel quel dans `$RGAA_PLUGINS_DIR` : `sidecar.toml` est le même
manifeste que les sidecars du dépôt (`examples/sidecar-echo`), lu par le même chargeur.

## Publier

Ajouter à `catalogue.json` une entrée `{"id", "version", "chemin": "agency-plugins/<id>"}` ; la version
doit être celle du manifeste. Le workflow `Skill checks` refuse alors l'entrée si :

- le catalogue, le manifeste ou un `sidecar.toml` est incohérent (`scripts/check-agency-catalogue.py --paths`) ;
- une skill du plugin n'est pas verte au Tier 1 SkillEvaluator épinglé, seuil 70 (job « Porte de publication
  du catalogue d'agences ») ;
- un sidecar n'est pas chargé ou ne rend pas de preuve valide (test `rgaa-analysis` `agency_catalogue`).

Le refus est prouvé à chaque exécution : une skill volontairement invalide
(`scripts/tests/fixtures/agency-tier1-rouge`) passe par le même Tier 1 et la porte doit la refuser.

`agence-exemple` est un plugin fictif qui sert de modèle.
