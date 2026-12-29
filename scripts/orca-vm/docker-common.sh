# Sourced by the docker-* recipe scripts. stdout is reserved for the recipe JSON: log to stderr.
image_base=holo-rgaa-orca:base
image_auth=holo-rgaa-orca:auth
auth_container=holo-rgaa-orca-auth
project_root=/root/Holo-RGAA
key="${ORCA_DOCKER_SSH_KEY:-$HOME/.ssh/orca-holo-rgaa-docker}"
known_hosts="$HOME/.ssh/known_hosts"

die() { echo "$*" >&2; exit 1; }

ensure_key() {
  [ -f "$key" ] && return
  mkdir -p "$(dirname "$key")"
  ssh-keygen -q -t ed25519 -N '' -C orca-holo-rgaa-docker -f "$key" >&2
}

container_name() { printf 'orca-%s-%s' "${ORCA_RECIPE_ID:-docker-ssh}" "$1" | tr -c 'a-zA-Z0-9_.-' '-' | cut -c1-63; }

# Container named by the lifecycle payload on stdin: userData.resourceId, else the instance label.
container_from_payload() {
  local ids
  ids="$(node -e 'let s="";process.stdin.on("data",c=>s+=c).on("end",()=>{const d=JSON.parse(s||"{}");
    process.stdout.write((d.recipeResult?.userData?.resourceId??"")+"\n"+(d.instanceId??process.env.ORCA_VM_INSTANCE_ID??""))})')"
  local resource="${ids%%$'\n'*}" instance="${ids#*$'\n'}"
  if [ -n "$resource" ]; then echo "$resource"; return; fi
  [ -n "$instance" ] || die "lifecycle payload has neither userData.resourceId nor instanceId"
  docker ps -aq --filter "label=orca.instance=$instance" | head -1
}

# Waits for sshd's host key, then prints the published localhost port.
wait_ready() {
  local name="$1" i
  for i in $(seq 60); do
    if docker exec "$name" test -s /etc/ssh/ssh_host_ed25519_key.pub 2>/dev/null; then
      docker port "$name" 22/tcp | sed -n 's/^127\.0\.0\.1://p' | head -1
      return
    fi
    [ "$(docker inspect -f '{{.State.Running}}' "$name")" = true ] || { docker logs "$name" >&2; die "container $name exited"; }
    sleep 1
  done
  die "container $name: sshd host key never appeared"
}

# Trusts the key read through local docker exec (the trusted channel) for this endpoint only.
record_host_key() {
  local name="$1" port="$2" pub
  pub="$(docker exec "$name" cut -d' ' -f1,2 /etc/ssh/ssh_host_ed25519_key.pub)"
  mkdir -p "$(dirname "$known_hosts")"; touch "$known_hosts"
  ssh-keygen -q -R "[127.0.0.1]:$port" -f "$known_hosts" >/dev/null 2>&1 || true
  echo "[127.0.0.1]:$port $pub" >>"$known_hosts"
}

ssh_check() {
  local port="$1" i
  for i in $(seq 20); do
    ssh -i "$key" -p "$port" -o BatchMode=yes -o IdentitiesOnly=yes -o StrictHostKeyChecking=yes \
      -o UserKnownHostsFile="$known_hosts" root@127.0.0.1 'claude --version' >&2 && return
    sleep 1
  done
  die "ssh to 127.0.0.1:$port failed"
}

emit_result() {
  node -e 'const [name,port,key,root]=process.argv.slice(1); console.log(JSON.stringify({schemaVersion:1,
    connection:{type:"ssh",projectRoot:root,target:{label:name,host:"127.0.0.1",port:Number(port),
      username:"root",identityFile:key,identitiesOnly:true}},
    userData:{provider:"docker",resourceId:name}}))' "$1" "$2" "$key" "$project_root"
}
