#!/usr/bin/env bash
# N02 box 5 (owner decision of 2 December 2026, issue #529): a default-deny
# egress namespace for the one native GET to 1.1.1.1:80.
#
# Only on an ephemeral GitHub-hosted runner, as root (sudo):
#   tools/n02_internet_netns.sh setup
#   tools/n02_internet_netns.sh run <command...>   # as $SUDO_USER inside the namespace
#   tools/n02_internet_netns.sh dump <directory>   # our own tables only
#   tools/n02_internet_netns.sh teardown
#
# Allowed from the namespace: loopback (the HTTP oracle), 1.1.1.1 UDP/TCP 53
# (the agreed resolver) and 1.1.1.1 TCP 80 (the one destination). Everything
# else is rejected inside the namespace and dropped again on the host forward
# path: other destinations, private ranges, metadata endpoints and IPv6.
# Nothing is forwarded into the namespace except return traffic.
set -euo pipefail

NS=n02inet
HOST_IF=n02h
NS_IF=n02g
HOST_IP=10.203.0.1
NS_IP=10.203.0.2
PEER=1.1.1.1

if [ "${GITHUB_ACTIONS:-}" != true ] || [ "${RUNNER_ENVIRONMENT:-}" != github-hosted ]; then
  echo "n02_internet_netns: refusing: only on an ephemeral GitHub-hosted runner" >&2
  exit 2
fi
if [ "$(id -u)" != 0 ]; then
  echo "n02_internet_netns: run with sudo" >&2
  exit 2
fi

setup() {
  ip netns add "$NS"
  ip link add "$HOST_IF" type veth peer name "$NS_IF"
  ip link set "$NS_IF" netns "$NS"
  ip address add "$HOST_IP/30" dev "$HOST_IF"
  ip link set "$HOST_IF" up
  ip netns exec "$NS" ip link set lo up
  ip netns exec "$NS" ip address add "$NS_IP/30" dev "$NS_IF"
  ip netns exec "$NS" ip link set "$NS_IF" up
  ip netns exec "$NS" ip route add default via "$HOST_IP"
  ip netns exec "$NS" sysctl -qw net.ipv6.conf.all.disable_ipv6=1 net.ipv6.conf.default.disable_ipv6=1
  # `ip netns exec` bind-mounts this over /etc/resolv.conf: libslirp reads only 1.1.1.1.
  mkdir -p "/etc/netns/$NS"
  printf 'nameserver %s\n' "$PEER" > "/etc/netns/$NS/resolv.conf"
  ip netns exec "$NS" nft -f - <<NFT
table inet n02 {
  chain output {
    type filter hook output priority 0; policy drop;
    oif "lo" accept
    ct state established,related accept
    ip daddr $PEER udp dport 53 accept
    ip daddr $PEER tcp dport { 53, 80 } accept
    counter reject
  }
  chain input {
    type filter hook input priority 0; policy drop;
    iif "lo" accept
    ct state established,related accept
    counter drop
  }
  chain forward {
    type filter hook forward priority 0; policy drop;
  }
}
NFT
  sysctl -qw net.ipv4.ip_forward=1
  local uplink
  uplink=$(ip -4 route show default | awk '{print $5; exit}')
  nft -f - <<NFT
table inet n02host {
  chain forward {
    type filter hook forward priority -1; policy accept;
    iifname "$HOST_IF" ip saddr $NS_IP ip daddr $PEER udp dport 53 accept
    iifname "$HOST_IF" ip saddr $NS_IP ip daddr $PEER tcp dport { 53, 80 } accept
    oifname "$HOST_IF" ct state established,related accept
    iifname "$HOST_IF" counter drop
    oifname "$HOST_IF" counter drop
  }
  chain postrouting {
    type nat hook postrouting priority 100;
    ip saddr $NS_IP oifname "$uplink" masquerade
  }
}
NFT
  # The runner's iptables FORWARD chain (Docker sets policy DROP in its own
  # table) must pass exactly the same path; nothing else is opened.
  iptables -I FORWARD 1 -i "$HOST_IF" -s "$NS_IP" -d "$PEER" -p udp --dport 53 -j ACCEPT
  iptables -I FORWARD 1 -i "$HOST_IF" -s "$NS_IP" -d "$PEER" -p tcp -m multiport --dports 53,80 -j ACCEPT
  iptables -I FORWARD 1 -o "$HOST_IF" -m conntrack --ctstate ESTABLISHED,RELATED -j ACCEPT
}

# The caller passes PATH and HOME explicitly (sudo's secure_path and root HOME
# would otherwise replace them): sudo -E env "PATH=$PATH" "HOME=$HOME" ...
run() {
  local user=${SUDO_USER:?run through sudo from the runner user}
  case "${HOME:-/root}" in /root|/root/*) echo "n02_internet_netns: pass the runner HOME explicitly" >&2; exit 2 ;; esac
  exec ip netns exec "$NS" sudo -u "$user" \
    --preserve-env=PATH,HOME,GITHUB_ACTIONS,RUNNER_ENVIRONMENT,RUNNER_TEMP,NOS_BUILD_DIR,NOS_TARGET_DIR,CARGO_TARGET_DIR,CARGO_NET_OFFLINE,NOS_QEMU_MACHINE,OS_OVMF_CODE,OS_OVMF_VARS,RUSTUP_HOME,CARGO_HOME,LD_LIBRARY_PATH,pythonLocation \
    -- "$@"
}

dump() {
  local out=${1:?directory}
  mkdir -p "$out"
  ip netns exec "$NS" nft list table inet n02 > "$out/nft-namespace.txt"
  nft list table inet n02host > "$out/nft-host.txt"
  iptables -S FORWARD | grep -- "$HOST_IF" > "$out/iptables-forward.txt" || true
  chmod a+r "$out"/*.txt
}

teardown() {
  # No matching rule must not abort teardown under pipefail.
  iptables -S FORWARD | { grep -- "$HOST_IF" || true; } | sed 's/^-A /-D /' | while read -r rule; do
    # shellcheck disable=SC2086
    iptables $rule || true
  done
  nft delete table inet n02host 2>/dev/null || true
  ip link delete "$HOST_IF" 2>/dev/null || true
  ip netns delete "$NS" 2>/dev/null || true
  rm -rf "/etc/netns/$NS"
}

case "${1:-}" in
  setup) setup ;;
  run) shift; run "$@" ;;
  dump) dump "${2:-}" ;;
  teardown) teardown ;;
  *) echo "usage: $0 setup|run <command...>|dump <directory>|teardown" >&2; exit 2 ;;
esac
