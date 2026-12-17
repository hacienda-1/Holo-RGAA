# Comparaison SEO, AEO et GEO

Proposition pour revue humaine, liée à #942. Ouvrir [la maquette autonome](comparaison.PROTOTYPE.html) dans un navigateur. Toutes les données sont fictives.

## Paires de pages (#943)

Proposer une paire quand les titres, les H1 et les chemins indiquent la même fonction dans la même langue. Montrer ces indices et les URL finales. Dédupliquer les redirections. Limiter la collecte à 50 pages publiques par site, à profondeur identique. Signaler le plafond atteint.

Le relecteur peut choisir une autre URL du lot ou retirer une paire. En cas de plusieurs candidates, demander un choix. Confirmer en lot les paires non ambiguës. Une page ne compte qu’une fois. Afficher les pages isolées à part. Pour trois sites ou plus, garder les fonctions représentées partout.

## Mesures et classement (#944, #945)

Figer la version des contrôles, le mode de rendu et la fenêtre de collecte pour le lot. Pour chaque fonction, retenir les mêmes couples fonction et contrôle sur tous les sites.

| Contrôle | Preuve | Traitement proposé |
| --- | --- | --- |
| O01 | Titre extrait du HTML complet | Présence d’un titre non vide |
| A06 | Longueur et structure de la réponse | Signal automatique, sans juger la qualité |
| G04 | Valeur de sameAs dans le JSON-LD complet | Signal si le type Organization est pertinent partout |
| G01, G02 | Données GA4 privées | Exclusion du classement public |

Exclure par défaut tout contrôle sans règle de comparaison explicite. Pour un contrôle mixte, isoler seulement une mesure automatique indépendante. Exclure tout jugement humain et les critères RGAA. Une erreur, une capture incomplète ou un contrôle non applicable retire la mesure pour tous. Conserver le motif et la preuve disponible dans le détail.

Afficher le nombre de signaux présents divisé par le nombre de mesures communes, à poids égaux. Classer par fraction exacte, ex æquo en cas d’égalité. Afficher la couverture commune sur les mesures prévues et le nombre de fonctions confirmées. Une seule paire ou une couverture partielle entraîne un avertissement. Suspendre le classement si le dénominateur est nul, si les échantillons sont incompatibles ou si une sélection est modifiée.

## Parcours à tester (#946)

1. Avant confirmation, vérifier que le terminal et le tableau de bord suspendent le classement.
2. Confirmer les tarifs. Retrouver la différence de titre qui explique le rang, puis justifier pourquoi G04 est exclu même pour A.
3. Retirer la confirmation. Vérifier que les deux rangs disparaissent.

Le rapport reprend les preuves, les exclusions, les URL et la date du même lot que le terminal. Recueillir l’avis du relecteur sur la distinction entre couverture et rang.

## Accès proposé (#947)

Respecter les restrictions du Spider et les refus de collecte, sans identifiants ni cookies de session. Exclure toute page restreinte et conserver le motif. Réserver la consultation aux membres du projet et les décisions aux relecteurs identifiés. Conserver les preuves minimales selon la durée et la suppression de l’audit parent. Appliquer la revue et l’approbation existantes avant tout partage client. Isoler les données privées des sites détenus du comparatif public.
