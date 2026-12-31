# Read by the other release scripts, from the repository's folder.
mkdir -p build/release

# The Firebase project that the downloads sync through, from .env; see .env.example. Nothing from web/.env.local or Local.xcconfig.
setting() { [ ! -f .env ] || sed -nE "s/^$1=[\"']?([^\"' ]*)[\"']?[[:space:]]*\$/\1/p" .env | tail -1; }
firebase_project=$(setting FIREBASE_PROJECT) firebase_key=$(setting FIREBASE_KEY) google_client=$(setting GOOGLE_CLIENT_ID)
if [ -n "$firebase_project" ] && [ -n "$firebase_key" ]; then
  [[ "$google_client" == *.apps.googleusercontent.com ]] || { echo "GOOGLE_CLIENT_ID in .env is missing or not a client ID" >&2; exit 1; }
  firebase_shared=1
  echo "syncing through the Firebase project $firebase_project"
else
  firebase_project='' firebase_key='' google_client='' firebase_shared=''
  echo "no Firebase project in .env: the app will ask for one"
fi

build_page() {
  (cd web && VITE_FIREBASE_PROJECT=$firebase_project VITE_FIREBASE_KEY=$firebase_key VITE_FIREBASE_SHARED=$firebase_shared npx vite build --outDir "../$1" --emptyOutDir --logLevel error)
  # What the app puts on servers as their monitor.
  mkdir -p "$1/monitor"
  cp apple/App/Resources/Hub/hub-*.gz "$1/monitor/" || { echo "run scripts/build-hub.sh first" >&2; exit 1; }
}

# Ends the script if a folder holds the path of your home folder or an ID from Local.xcconfig that is not in .env.
nothing_private() {
  local own
  while read -r own; do
    # The app still knows its old name, to read old exports.
    [ "$own" = kodescape-shell ] && continue
    [ -n "$firebase_shared" ] && { [ "$own" = "$firebase_project" ] || [ "$own" = "$firebase_key" ] || [ "$own" = "$google_client" ]; } && continue
    grep -qF -- "$own" apple/Config/Product.xcconfig && continue
    if grep -rqF -- "$own" "$1"; then echo "something of yours is in $1: ${own:0:12}…" >&2; exit 1; fi
  done < <(echo "$HOME"; [ ! -f apple/Config/Local.xcconfig ] || sed -nE 's/^[A-Z_]+ = (.{8,})$/\1/p' apple/Config/Local.xcconfig)
}

# Builds the Mac, iPhone and iPad app: destination, folder, then further settings.
build_apple() {
  local destination=$1 derived=$2
  shift 2
  xcodebuild -skipPackagePluginValidation -project apple/App.xcodeproj -scheme "App (download)" -configuration Download \
    -destination "$destination" -derivedDataPath "$derived" FIREBASE_PROJECT="$firebase_project" FIREBASE_KEY="$firebase_key" \
    FIREBASE_SHARED="$firebase_shared" GOOGLE_CLIENT_ID="$google_client" "$@" build
}

sums() {
  (cd build/release && shasum -a 256 [Kk]eymoor* >SHA256SUMS && cat SHA256SUMS)
  # Installed apps only take an update whose list is signed with the release key; see docs/Building.md.
  local key
  key=$(setting RELEASE_KEY)
  if [ -n "$key" ]; then
    # release-android.sh exports linker flags for Android, which break a program built for this computer.
    env -u RUSTFLAGS cargo run -q --release --manifest-path core/Cargo.toml -p update --bin release-key -- sign "${key/#\~/$HOME}" build/release "$version"
  else
    echo "no RELEASE_KEY in .env: installed apps will not offer this version as an update" >&2
  fi
}
