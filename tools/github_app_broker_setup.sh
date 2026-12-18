#!/usr/bin/env bash
# Root setup for the GitHub App key broker (#494 c7587658686; B review c7587811356, M1-M4).
# The owner runs this as root, only after security approval on this exact file: check its sha256 against the
# value in the PR first. It never prints key bytes or tokens.
#
# usage: github_app_broker_setup.sh --operator USER --source TOOLS_DIR --new-key FILE --client-id-file FILE
#   --source          the reviewed checkout's tools/ directory (files are copied, then hashed)
#   --new-key         a fresh key delivered directly to a private root directory (M1), never via a
#                     client account. The input key is removed only after the status check.
#   --client-id-file  the App's client ID (not a secret)
set -euo pipefail
umask 077
export PATH=/usr/sbin:/usr/bin:/sbin:/bin

# sha256 of the reviewed files; tools/tests/test_github_app_broker.py keeps them in step.
EXPECTED_SHA256=(
  "github_app_broker.py 6f05080453f9835431cb8218a0eb282abf58b00cf1068b6313f6b6aa0fb43b87"
  "github_app_token.py 2252160ccc999b6667f55a9e09a8f016ec3428421cbc28bbc7599b265add78af"
  "baryonos-ghapp.service fd086bc20462bf389795e5f9c6251604021df82e6a8e1208f707ff4ecb6756f5"
)
LIB=/usr/local/lib/baryonos-ghapp
CONF=/etc/baryonos-ghapp
STATE=/var/lib/baryonos-ghapp
UNIT=/etc/systemd/system/baryonos-ghapp.service
SOCKET=/run/baryonos-ghapp/broker.sock

die() { echo "setup: $*" >&2; exit 1; }

operator="" source="" new_key="" client_id_file=""
while (($#)); do
  case "$1" in
    --operator) operator=${2:?}; shift 2 ;;
    --source) source=${2:?}; shift 2 ;;
    --new-key) new_key=${2:?}; shift 2 ;;
    --client-id-file) client_id_file=${2:?}; shift 2 ;;
    *) die "unknown argument: $1" ;;
  esac
done
[[ $EUID -eq 0 ]] || die "run as root"
[[ -n $operator && -n $source && -n $new_key && -n $client_id_file ]] || die "missing argument"
[[ $operator =~ ^[a-z_][a-z0-9_-]*$ ]] || die "invalid operator name"
id "$operator" >/dev/null 2>&1 || die "unknown operator user"
operator_uid=$(id -u "$operator")
[[ $operator_uid != 0 ]] || die "the operator must not be root"
operator_home=$(getent passwd "$operator" | cut -d: -f6)
old_key=$operator_home/.config/github-apps/baryonos-monitor.pem

# First install only. Refuse an existing installation before making any system changes.
check_inputs() {
  local key=$1 state=$2 private=$3
  [[ ! -e $state && ! -L $state ]] || return 1
  [[ ${key%/*} == "$private" && ${key##*/} =~ ^[a-zA-Z0-9_-]+[.]pem$ ]] || return 1
  [[ -d $private && ! -L $private && $(stat -c '%u:%a' "$private") == "$EUID:700" ]] || return 1
  [[ -f $key && ! -L $key && $(stat -c '%u:%a:%h' "$key") == "$EUID:600:1" ]] || return 1
}
check_inputs "$new_key" "$STATE" /root || die "need a fresh root-only key and no previous state"
[[ ! -e $UNIT && ! -L $UNIT && ! -e $CONF && ! -L $CONF && ! -e $LIB && ! -L $LIB ]] \
  || die "refusing to overwrite an existing installation"

stage=$(mktemp -d /root/baryonos-ghapp-setup.XXXXXX)
# Only remove paths created by this first install. Leave both input keys untouched
# until the service is usable. Account and group creation is idempotent on retry.
made_conf=0 made_lib=0 made_unit=0 made_state=0 started=0 enabling=0 committed=0
rollback_install() {
  if ((committed)); then return 0; fi
  if ((started)); then systemctl stop baryonos-ghapp.service || return 1; fi
  if ((enabling)); then systemctl disable baryonos-ghapp.service || return 1; fi
  if ((made_state)); then
    rm -f -- "$STATE/app.pem" "$STATE/client-id"
    rmdir -- "$STATE"
  fi
  if ((made_unit)); then rm -f -- "$UNIT"; fi
  if ((made_lib)); then
    rm -f -- "$LIB/github_app_broker.py" "$LIB/github_app_token.py"
    rmdir -- "$LIB"
  fi
  if ((made_conf)); then
    rm -f -- "$CONF/clients"
    rmdir -- "$CONF"
  fi
  if ((made_unit)); then systemctl daemon-reload; fi
}
cleanup() {
  rm -rf "$stage"
  # A committed install is the result, not a leftover.
  ((committed)) && return 0
  local status=0 kept=() path
  rollback_install || status=$?
  # A retry refuses to overwrite leftovers, so name exactly the ones this run created and left.
  ((made_unit)) && kept+=("$UNIT")
  ((made_lib)) && kept+=("$LIB")
  ((made_conf)) && kept+=("$CONF")
  ((made_state)) && kept+=("$STATE")
  local left=()
  for path in "${kept[@]}"; do [[ -e $path || -L $path ]] && left+=("$path"); done
  ((status == 0 && ${#left[@]} == 0)) && return 0
  echo "setup: rollback incomplete: a stop, disable, removal or daemon-reload failed." >&2
  echo "Recovery: systemctl stop baryonos-ghapp.service; systemctl disable baryonos-ghapp.service;" >&2
  echo "  confirm it is inactive, remove only these paths from this run: ${left[*]:-none};" >&2
  echo "  run systemctl daemon-reload, then retry setup. Both input keys were left untouched." >&2
  return 1
}
trap cleanup EXIT
as_operator() { runuser -u "$operator" -- "$@"; }

# M2: unprivileged source reads, followed by checks of the root-only copies.
for name in github_app_broker.py github_app_token.py systemd/baryonos-ghapp.service; do
  as_operator cat -- "$source/$name" >"$stage/${name##*/}"
done
for entry in "${EXPECTED_SHA256[@]}"; do
  name=${entry%% *} want=${entry##* }
  got=$(sha256sum "$stage/$name" | cut -d' ' -f1)
  [[ $got == "$want" ]] || die "sha256 mismatch for $name: not the reviewed file"
done

# Compare the public halves, including when private encodings differ. The operator
# never receives the new key. Only the operator reads the old key and client ID.
openssl pkey -in "$new_key" -passin pass: -pubout -out "$stage/new.pub" 2>/dev/null \
  || die "invalid replacement key"
as_operator openssl pkey -in "$old_key" -passin pass: -pubout >"$stage/old.pub" 2>/dev/null \
  || die "the previous public key could not be verified"
if cmp -s "$stage/old.pub" "$stage/new.pub"; then
  die "M1: generate a different key"
else
  [[ $? == 1 ]] || die "key comparison failed"
fi
client_id=$(as_operator cat -- "$client_id_file" | tr -d '[:space:]')
[[ $client_id =~ ^[A-Za-z0-9.]+$ ]] || die "the client ID file holds no valid client ID"

# Step 1 (M3): key owner and socket clients are separate groups; the operator joins only the clients group.
getent group baryonos-ghapp-clients >/dev/null || groupadd --system baryonos-ghapp-clients
getent group baryonos-ghapp >/dev/null || groupadd --system baryonos-ghapp
if ! id baryonos-ghapp >/dev/null 2>&1; then
  useradd --system --gid baryonos-ghapp --no-create-home --home-dir "$STATE" \
    --shell /usr/sbin/nologin baryonos-ghapp
fi
[[ $(getent passwd baryonos-ghapp | cut -d: -f7) == /usr/sbin/nologin ]] || die "broker user must have no login shell"
passwd -l baryonos-ghapp >/dev/null
for group in $(id -nG "$operator"); do
  [[ $group != baryonos-ghapp ]] || die "M3: the operator is in the key owner's group; remove it first"
done
usermod -aG baryonos-ghapp-clients "$operator"

# Step 2 (M2): root-owned code, unit and client list outside every checkout.
mkdir -m 0755 "$CONF"
made_conf=1
mkdir -m 0755 "$LIB"
made_lib=1
install -o root -g root -m 0644 "$stage/github_app_broker.py" "$stage/github_app_token.py" "$LIB/"
(set -C; : >"$UNIT")
made_unit=1
install -o root -g root -m 0644 "$stage/baryonos-ghapp.service" "$UNIT"
printf '%s\n' "$operator_uid" >"$stage/clients"
install -o root -g root -m 0644 "$stage/clients" "$CONF/clients"
rm -f "$CONF/write-enabled" # write roles stay off until B has verified the installed boundary

# Step 3 (M1): only the new key, only in the broker's state directory; keep the input until verification.
mkdir -m 0700 "$STATE" || die "refusing to replace existing state"
made_state=1
install -o baryonos-ghapp -g baryonos-ghapp -m 0600 "$new_key" "$STATE/app.pem"
printf '%s\n' "$client_id" >"$stage/client-id"
install -o baryonos-ghapp -g baryonos-ghapp -m 0600 "$stage/client-id" "$STATE/client-id"
chown baryonos-ghapp:baryonos-ghapp "$STATE"

# Step 4: start the broker and check it as the operator (runuser starts with the new group list).
systemd-analyze verify "$UNIT"
systemctl daemon-reload
started=1
systemctl start baryonos-ghapp.service
for _ in $(seq 20); do [[ -S $SOCKET ]] && break; sleep 0.5; done
[[ -S $SOCKET ]] || die "the broker socket did not appear; see journalctl -u baryonos-ghapp"
runuser -u "$operator" -- /usr/bin/python3 -I -B "$LIB/github_app_broker.py" request '{"op": "status"}' \
  || die "status check failed; the old key is kept; see journalctl -u baryonos-ghapp"

enabling=1
systemctl enable baryonos-ghapp.service
committed=1

# Step 5: remove the input files only after the broker works.
finish_install() {
local cleanup_failed=0
shred -u -- "$new_key" || cleanup_failed=1
# shellcheck disable=SC2016 # $1 expands in the operator's shell
as_operator sh -c '[ ! -e "$1" ] || shred -u -- "$1"' sh "$old_key" || cleanup_failed=1

if ((cleanup_failed)); then
  echo "Partial completion. The service is installed. Do not repeat setup." >&2
  echo "Keep writes disabled. Securely remove any remaining input key copies and complete the steps below." >&2
fi
cat <<'EOF'
Remaining owner steps:
  1. Delete every OLD private key in the App settings, keeping only the key created for this setup (M1).
  2. Log out and back in so running sessions get the baryonos-ghapp-clients group;
     until then they cannot reach the socket and the monitor role fails closed.
  3. Have the installed boundary reviewed. Write roles stay disabled pending explicit approval.
EOF
return "$cleanup_failed"
}
finish_install
echo "Installed. sha256 of the installed files:"
sha256sum "$LIB/github_app_broker.py" "$LIB/github_app_token.py" "$UNIT" "$CONF/clients"
