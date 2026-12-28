#!/usr/bin/env bash
# Put one app on the website: copy its file into the downloads folder and name it in
# apps.json, which the home page reads. The list is replaced last, in one step.
#
#   scripts/publish-downloads.sh <folder> <android|windows|mac> <version> <file>
set -euo pipefail

folder="${1:?folder}" device="${2:?device}" version="${3:?version}" file="${4:?file}"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "version must be x.y.z" >&2; exit 2; }
case "$device" in
  android) name="sharely-$version.apk" ;;
  windows) name="sharely-$version-setup.exe" ;;
  mac) name="sharely-$version.dmg" ;;
  *) echo "device must be android, windows or mac" >&2; exit 2 ;;
esac

mkdir -p "$folder"
install -m 644 "$file" "$folder/$name"
python3 - "$folder" "$device" "$version" "$name" <<'PY'
import hashlib, json, os, sys
folder, device, version, name = sys.argv[1:]
path = os.path.join(folder, "apps.json")
apps = json.load(open(path)) if os.path.exists(path) else {}
data = open(os.path.join(folder, name), "rb").read()
apps[device] = {"file": name, "version": version, "bytes": len(data), "sha256": hashlib.sha256(data).hexdigest()}
with open(path + ".new", "w") as out:
    json.dump(apps, out, indent=2)
    out.write("\n")
os.chmod(path + ".new", 0o644)
os.replace(path + ".new", path)
PY
echo "published $folder/$name"
