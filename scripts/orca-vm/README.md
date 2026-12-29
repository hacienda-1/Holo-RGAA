# Environnement par workspace : Docker via SSH (`docker-ssh`)

Recette `docker-ssh` d'`orca.yaml` : chaque workspace Orca tourne dans son propre conteneur
Docker sur ce VPS, joint en SSH sur un port `127.0.0.1` aléatoire. Gratuit, jetable.

## Une seule fois

1. Docker joignable par l'utilisateur qui fait tourner Orca, sans sudo : le démon rootless
   (`systemctl --user start docker`, contexte `rootless`) ou le groupe `docker`. `docker ps` doit répondre.
2. Image de base (outils, rustup, Claude Code, sans connexion) :
   `scripts/orca-vm/docker-base-image.sh`
3. Connexion Claude cuite dans l'image `holo-rgaa-orca:auth` :
   ```bash
   scripts/orca-vm/docker-auth.sh start
   docker exec -it holo-rgaa-orca-auth claude auth login   # interactif : URL + code
   scripts/orca-vm/docker-auth.sh commit                    # refuse si non connecté
   ```
   À refaire quand la session Claude expire, ou après une reconstruction de l'image de base.
4. Vérifier : `orca vm recipe doctor docker-ssh --provision --json`.

## Secrets

- Aucun secret dans un fichier du dépôt ni dans une image. Le jeton Git (`GH_TOKEN`,
  `GITHUB_TOKEN` ou `gh auth token`) passe par `docker run -e GH_TOKEN` et ne vit que dans
  l'environnement du PID 1 du conteneur ; `git-credential-orca-env` le lit à la demande.
- La clé SSH du poste vers les conteneurs : `~/.ssh/orca-holo-rgaa-docker` (hors dépôt,
  créée au premier `create`).
- La connexion Claude vit dans l'image `holo-rgaa-orca:auth` : ne la poussez sur aucun registre.

## Cycle de vie

`create` lance le conteneur (idempotent par `ORCA_VM_INSTANCE_ID`), inscrit sa clé d'hôte,
lue via `docker exec`, dans `~/.ssh/known_hosts` pour ce seul port, clone le dépôt dans
`/root/Holo-RGAA` et émet le bloc `connection.type: "ssh"`. `suspend`/`resume` font
`docker stop`/`start` (le port peut changer, `resume` réémet). `destroy` fait `docker rm -f`.
