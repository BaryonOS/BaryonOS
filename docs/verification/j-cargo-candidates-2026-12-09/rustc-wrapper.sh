#!/bin/sh
# RUSTC_WRAPPER used for both attribution builds (build artefacts only; the
# published files are never modified). For x86_64-unknown-none binary crates it
# adds `-C save-temps` and an lld link map in $JMAPS. With JDBG=1 it also adds
# line tables to every x86_64-unknown-none compile, keeps them in the final link
# (`-C strip=none`) and replaces the probe-only `--strip-all` link argument with
# lld's default `-O1`. The audit accepts that build only where its loaded
# sections equal the published bytes.
rc=$1; shift
case " $* " in *" --target x86_64-unknown-none "*|*"--target=x86_64-unknown-none"*) ;; *) exec "$rc" "$@" ;; esac
extra=""
if [ "$JDBG" = 1 ]; then
  n=$#; i=0
  while [ $i -lt $n ]; do a=$1; shift; i=$((i+1)); [ "$a" = "link-arg=--strip-all" ] && a="link-arg=-O1"; set -- "$@" "$a"; done
  extra="-C debuginfo=line-tables-only"
fi
case " $* " in *" --crate-type bin "*)
  name=$(printf '%s\n' "$@" | awk 'p{print;exit} $0=="--crate-name"{p=1}')
  mkdir -p "$JMAPS"
  [ "$JDBG" = 1 ] && extra="$extra -C strip=none"
  exec "$rc" "$@" $extra -C save-temps -C "link-arg=-Map=$JMAPS/$name.map" ;;
esac
exec "$rc" "$@" $extra
