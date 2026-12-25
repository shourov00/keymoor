# Read by the other release scripts, from the repository's folder.
mkdir -p build/release

# The page without anybody's own Firebase project from web/.env.local.
build_page() {
  (cd web && VITE_FIREBASE_PROJECT= VITE_FIREBASE_KEY= npx vite build --outDir "../$1" --emptyOutDir --logLevel error)
  # What the app puts on servers as their monitor.
  mkdir -p "$1/monitor"
  cp apple/App/Resources/Hub/hub-*.gz "$1/monitor/" || { echo "run scripts/build-hub.sh first" >&2; exit 1; }
}

# Ends the script if a folder holds the path of your home folder or an ID from Local.xcconfig.
nothing_private() {
  local own
  while read -r own; do
    # The app still knows its old name, to read old exports.
    [ "$own" = kodescape-shell ] && continue
    grep -qF -- "$own" apple/Config/Product.xcconfig && continue
    if grep -rqF -- "$own" "$1"; then echo "something of yours is in $1: ${own:0:12}…" >&2; exit 1; fi
  done < <(echo "$HOME"; [ ! -f apple/Config/Local.xcconfig ] || sed -nE 's/^[A-Z_]+ = (.{8,})$/\1/p' apple/Config/Local.xcconfig)
}

sums() {
  (cd build/release && shasum -a 256 [Kk]eymoor* >SHA256SUMS && cat SHA256SUMS)
}
