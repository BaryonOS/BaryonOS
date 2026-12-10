#!/usr/bin/env bash
# Root setup for the GitHub App key broker (#494 c7587658686; B review c7587811356, M1-M4).
# The owner runs this as root, only after B's GO on this exact file: check its sha256 against the
# value in the PR first. It never prints key bytes or tokens.
#
# usage: github_app_broker_setup.sh --operator USER --source TOOLS_DIR --new-key FILE --client-id-file FILE
#   --source          the reviewed checkout's tools/ directory (files are copied, then hashed)
#   --new-key         a NEW private key generated in the App settings for this setup (M1); it is
#                     shredded after installation
#   --client-id-file  the App's client ID (not a secret)
set -euo pipefail
umask 077
export PATH=/usr/sbin:/usr/bin:/sbin:/bin

# sha256 of the reviewed files; tools/tests/test_github_app_broker.py keeps them in step.
EXPECTED_SHA256=(
  "github_app_broker.py 4dc8c7281a78a7e0578e06bda5ea8767a025eabaeba0c5a028f435a91f89362f"
  "github_app_token.py c731b461e2680253f0ebc755e825a1727fa28f65c5ab0e089a01f81557ec5722"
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
[[ $operator != root ]] || die "the operator must not be root"
id "$operator" >/dev/null 2>&1 || die "unknown operator user"
operator_uid=$(id -u "$operator")
operator_home=$(getent passwd "$operator" | cut -d: -f6)
old_key=$operator_home/.config/github-apps/baryonos-monitor.pem

stage=$(mktemp -d /root/baryonos-ghapp-setup.XXXXXX)
cleanup() { [[ -f $stage/app.pem ]] && shred -u "$stage/app.pem"; rm -rf "$stage"; }
trap cleanup EXIT

# M2: copy first, then hash the root-only copies; the checkout itself is operator-writable.
install -m 0600 "$source/github_app_broker.py" "$source/github_app_token.py" \
  "$source/systemd/baryonos-ghapp.service" "$stage/"
for entry in "${EXPECTED_SHA256[@]}"; do
  name=${entry%% *} want=${entry##* }
  got=$(sha256sum "$stage/$name" | cut -d' ' -f1)
  [[ $got == "$want" ]] || die "sha256 mismatch for $name: not the reviewed file"
done

# M1: a new key, distinct from the key the operator could read.
# F1 (B c7588082074): root never opens an operator-writable path; the operator reads and shreds them,
# so a planted symlink reaches only what the operator could already reach. umask 077 keeps the copy 0600.
as_operator() { runuser -u "$operator" -- "$@"; }
as_operator cat -- "$new_key" >"$stage/app.pem" || die "the operator cannot read the new key"
openssl pkey -in "$stage/app.pem" -noout 2>/dev/null || die "the new key is not a private key"
if as_operator cat -- "$old_key" 2>/dev/null | cmp -s - "$stage/app.pem"; then
  die "M1: the new key equals the old key; generate a new private key in the App settings"
fi
client_id=$(tr -d '[:space:]' <"$client_id_file")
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
install -d -o root -g root -m 0755 "$LIB" "$CONF"
install -o root -g root -m 0644 "$stage/github_app_broker.py" "$stage/github_app_token.py" "$LIB/"
install -o root -g root -m 0644 "$stage/baryonos-ghapp.service" "$UNIT"
printf '%s\n' "$operator_uid" >"$stage/clients"
install -o root -g root -m 0644 "$stage/clients" "$CONF/clients"
rm -f "$CONF/write-enabled" # write roles stay off until B has verified the installed boundary

# Step 3 (M1): only the new key, only in the broker's state directory; shred the downloaded copy.
install -d -o baryonos-ghapp -g baryonos-ghapp -m 0700 "$STATE"
install -o baryonos-ghapp -g baryonos-ghapp -m 0600 "$stage/app.pem" "$STATE/app.pem"
printf '%s\n' "$client_id" >"$stage/client-id"
install -o baryonos-ghapp -g baryonos-ghapp -m 0600 "$stage/client-id" "$STATE/client-id"
as_operator shred -u -- "$new_key"

# Step 4: start the broker and check it as the operator (runuser starts with the new group list).
systemd-analyze verify "$UNIT"
systemctl daemon-reload
systemctl enable baryonos-ghapp.service
systemctl restart baryonos-ghapp.service
for _ in $(seq 20); do [[ -S $SOCKET ]] && break; sleep 0.5; done
[[ -S $SOCKET ]] || die "the broker socket did not appear; see journalctl -u baryonos-ghapp"
runuser -u "$operator" -- /usr/bin/python3 -I -B "$LIB/github_app_broker.py" request '{"op": "status"}' \
  || die "status check failed; the old key is kept; see journalctl -u baryonos-ghapp"

# Step 5: the operator-readable key copy goes only after the broker works.
# shellcheck disable=SC2016 # $1 expands in the operator's shell
as_operator sh -c '[ ! -e "$1" ] || shred -u -- "$1"' sh "$old_key"

echo "Installed. sha256 of the installed files:"
sha256sum "$LIB/github_app_broker.py" "$LIB/github_app_token.py" "$UNIT" "$CONF/clients"
cat <<'EOF'
Remaining owner steps:
  1. Delete every OLD private key in the App settings, keeping only the key created for this setup (M1).
  2. Log out and back in (or reboot) so running sessions get the baryonos-ghapp-clients group;
     until then they cannot reach the socket and the monitor role fails closed.
  3. Ask B to verify the installed boundary. Write roles stay off until then; only after B's GO:
     install -o root -g root -m 0644 /dev/null /etc/baryonos-ghapp/write-enabled
EOF
