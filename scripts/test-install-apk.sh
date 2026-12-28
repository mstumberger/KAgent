# Sourced by scripts/test-install.sh after test-install-gateway.sh (docs/specs/remote.md sections 8.5 and 14.1, scenario S-remote-24.1): the
# owner's app in the release, and the description of it. No Android tool is needed: aapt2 and apksigner are stand-ins.
app="$work/out/kagent.apk"; mkdir -p "$work/out"
describe() { # describe [FIELD=JSON ...]: the description of $app, with these fields changed ("FIELD=" takes it out)
  python3 - "$app" "$(git -C "$fake" rev-parse HEAD)" "$@" <<'PY'
import hashlib, json, sys
data = open(sys.argv[1], "rb").read()
said = {"versionCode": 7, "versionName": "0.0.4", "commit": sys.argv[2], "bytes": len(data), "sha256": hashlib.sha256(data).hexdigest(), "signerSha256": "ab" * 32}
for change in sys.argv[3:]:
    name, value = change.split("=", 1)
    if value: said[name] = json.loads(value)
    else: del said[name]
json.dump(said, open(sys.argv[1][:-4] + ".json", "w"))
PY
}

# 17a. refused before anything is changed
owner_case; commit apk1; build apk1; echo "the app" > "$app"; describe; fp0="$(fp)"
refused() { # refused NAME TEXT
  attempt --with-apk "$app" --restart
  check "--with-apk, $1: refused, nothing changed" '[ "$rc" = 1 ] && [[ "$out" == *"'"$2"'"* ]] && same_as "$fp0"'
}
describe 'commit="ffffffffffffffffffffffffffffffffffffffff"'; refused "an app of another commit" "another commit"
describe; echo "the App" > "$app"; refused "a changed byte" "SHA-256"
describe; echo "more" >> "$app"; refused "another size" "the size"
describe 'signerSha256='; refused "a description without its signer" "exactly the fields"
describe 'url="https://example.org"'; refused "a description with a field nobody knows" "exactly the fields"
describe 'versionCode=true'; refused "a version that is no number" "versionCode"
rm "$work/out/kagent.json"; refused "no description" "is missing"
describe; mv "$app" "$work/out/real"; ln -s "$work/out/real" "$app"; refused "a link" "is a link"
rm "$app"; mv "$work/out/real" "$app"

# 17b. in the release, and the same build again
attempt --with-apk "$app" --dry-run
check "--with-apk --dry-run says it and changes nothing" '[ "$rc" = 0 ] && [[ "$out" == *"would: offer the app"* ]] && same_as "$fp0"'
attempt --with-apk "$app" --restart; rel="$root/releases/$(id1)"
check "the app and its description are in the release, on its list, and not writable by others" '[ "$rc" = 0 ] && cmp -s "$app" "$rel/apk/kagent.apk" && cmp -s "$work/out/kagent.json" "$rel/apk/kagent.json" && grep -qx "F apk/kagent.apk" "$root/manifest/$(id1).list" && [ -z "$(find "$rel/apk" -perm /022 -print -quit)" ]'
attempt --with-apk "$app" --restart
check "the same build with the same app again: kept" '[ "$rc" = 0 ] && [[ "$out" == *"is this build"* ]]'
attempt --restart
check "the same build without the option: kept, the app stays" '[ "$rc" = 0 ] && [[ "$out" == *"is this build"* ]] && [ -f "$rel/apk/kagent.apk" ]'
echo "another app" > "$app"; describe; attempt --with-apk "$app" --restart
check "another app of the same commit: refused, the release is as it was" '[ "$rc" = 1 ] && [[ "$out" == *"other contents"* ]] && ! cmp -s "$app" "$rel/apk/kagent.apk"'
attempt --uninstall
check "--uninstall takes the app out with the release" '[ "$rc" = 0 ] && same_as "$fp0"'
attempt --restart; attempt --with-apk "$app" --restart
check "a release without an app gets none later" '[ "$rc" = 1 ] && [[ "$out" == *"installed without the app"* ]] && [ ! -e "$rel/apk" ]'

# 17c. the description is made from what the build tools say
# The build is ignored, as in the real repository (the cases before this one committed it with everything else).
printf "target/\nweb/dist/\n" >> "$fake/.git/info/exclude"
git -C "$fake" rm -r -q --cached --ignore-unmatch target web/dist
bt="$work/bt"; mkdir -p "$bt"; cp "$repo/scripts/describe-apk.py" "$fake/scripts/"; git -C "$fake" add scripts/describe-apk.py; git -C "$fake" commit -q -m describe
signer="$(printf 'cd%.0s' $(seq 32))"
tools_say() { # tools_say PACKAGE DN DIGESTS...
  printf '#!/bin/bash\necho "package: name='"'%s'"' versionCode='"'12'"' versionName='"'0.0.5'"' platformBuildVersionName='"'16'"'"\n' "$1" > "$bt/aapt2"
  { echo '#!/bin/bash'; echo "echo 'Signer #1 certificate DN: $2'"; for d in "${@:3}"; do echo "echo 'Signer #1 certificate SHA-256 digest: $d'"; done; } > "$bt/apksigner"
  chmod +x "$bt/aapt2" "$bt/apksigner"
}
tell() { rm -f "$work/out/kagent.json"; if out="$(python3 -I "$fake/scripts/describe-apk.py" "$app" --build-tools "$bt" 2>&1)"; then rc=0; else rc=$?; fi; }
tools_say org.kagent.app "CN=The owner" "$signer"
tell; check "describe-apk: a commit that is on no remote branch: refused" '[ "$rc" = 1 ] && [[ "$out" == *"push it first"* ]] && [ ! -e "$work/out/kagent.json" ]'
git -C "$fake" update-ref refs/remotes/origin/x HEAD
tell; check "describe-apk writes what the install takes" '[ "$rc" = 0 ] && grep -q "\"versionCode\": 12" "$work/out/kagent.json" && grep -q "$signer" "$work/out/kagent.json"'
build apk2; attempt --with-apk "$app" --restart
check "... and it is taken" '[ "$rc" = 0 ] && cmp -s "$app" "$root/releases/$(id1)/apk/kagent.apk"'
tools_say org.kagent.app.debug "CN=The owner" "$signer"; tell; check "describe-apk: a debug build: refused" '[ "$rc" = 1 ] && [[ "$out" == *"debug build"* ]]'
tools_say org.kagent.app "C=US, O=Android, CN=Android Debug" "$signer"; tell; check "describe-apk: the debug key: refused" '[ "$rc" = 1 ] && [[ "$out" == *"debug key"* ]]'
tools_say org.kagent.app "CN=x" "$signer" "$signer"; tell; check "describe-apk: two signers: refused" '[ "$rc" = 1 ] && [[ "$out" == *"2 signers"* ]]'
tools_say org.kagent.app "CN=x" "$signer"; echo x >> "$fake/Cargo.toml"; tell; check "describe-apk: uncommitted changes: refused" '[ "$rc" = 1 ] && [[ "$out" == *"uncommitted changes"* ]]'
git -C "$fake" checkout -q -- Cargo.toml
owner_case
