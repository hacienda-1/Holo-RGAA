# Comparer des pages publiques

Préparer un instantané JSON par origine, au format de `rgaa seo evaluer`, à partir de pages publiques collectées le même jour dans des conditions comparables. Choisir une profondeur identique et au plus 50 pages par site. Le premier fichier fournit les pages de référence.

```sh
rgaa seo comparer agence.json concurrent.json > comparaison.html
```

Ouvrir le fichier dans un navigateur. La comparaison fonctionne hors ligne. Utiliser uniquement des captures publiques. Un fichier importé ne permet pas de vérifier si la collecte initiale utilisait une session privée. Le rapport contient les adresses, les titres et les preuves des pages retenues dans le lot. Le conserver dans le périmètre du projet.

1. Examiner les suggestions fondées sur la fonction de la page, le titre, le H1 et le chemin. Les langues déclarées incompatibles sont exclues. Vérifier manuellement les langues inconnues.
2. Choisir une candidate en cas d’ambiguïté ou laisser la ligne incomplète. Une page ne peut figurer dans deux groupes complets.
3. Confirmer en lot. Toute modification masque les rangs et les preuves jusqu’à la prochaine confirmation. Le rechargement réinitialise la revue locale.

Le fichier écarte les réponses autres que HTTP 200, les corps vides ou tronqués, les URL hors origine, les paramètres de requête, les identifiants et les doublons. Il ne lance aucune collecte.

Les signaux proposés sont O01, O02, A06 et G04. Chaque signal automatique disponible pour toutes les pages d’un groupe vaut un point par site où il est présent. Les mesures A06 contradictoires et les preuves G04 ambiguës sont exclues. Le dénominateur est commun aux sites, les égalités conservent le même rang. La couverture indique combien de mesures entrent dans le classement. Les contrôles humains, les données privées de trafic et les taux RGAA ne participent pas au calcul.
