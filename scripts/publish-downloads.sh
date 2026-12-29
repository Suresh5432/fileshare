#!/usr/bin/env bash
# Put one app on the website: copy its file into the downloads folder and name it in
# apps.json, which the home page reads. The list is replaced last, in one step.
#
#   scripts/publish-downloads.sh <folder> <android|windows|mac|linux|linux-appimage> <version> <file>
#
# Or put a whole desktop release there: the installers, and the packages and latest.json
# from which installed apps update themselves (the artifact of desktop-release.yml):
#
#   scripts/publish-downloads.sh <folder> desktop <version> <artifact folder>
set -euo pipefail

if [ "${2:-}" = desktop ]; then
  folder="$1" version="${3:?version}" from="${4:?artifact folder}"
  one() { local found=("$from"/$1); [ ${#found[@]} = 1 ] && [ -f "${found[0]}" ] || { echo "expected one $1 in $from" >&2; exit 1; }; echo "${found[0]}"; }
  mac="$(one '*.dmg')" windows="$(one '*-setup.exe')" package="$(one '*.app.tar.gz')"
  deb="$(one '*.deb')" appimage="$(one '*.AppImage')"
  grep -q "\"version\": \"$version\"" "$from/latest.json" || { echo "latest.json is not for $version" >&2; exit 1; }
  mkdir -p "$folder"
  install -m 644 "$windows" "$package" "$deb" "$appimage" "$folder/"
  "$0" "$folder" mac "$version" "$mac"
  "$0" "$folder" windows "$version" "$windows"
  "$0" "$folder" linux "$version" "$deb"
  "$0" "$folder" linux-appimage "$version" "$appimage"
  install -m 644 "$from/latest.json" "$folder/latest.json.new"
  mv "$folder/latest.json.new" "$folder/latest.json"
  exit
fi

folder="${1:?folder}" device="${2:?device}" version="${3:?version}" file="${4:?file}"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "version must be x.y.z" >&2; exit 2; }
case "$device" in
  android) name="sharely-$version.apk" ;;
  windows) name="sharely-$version-setup.exe" ;;
  mac) name="sharely-$version.dmg" ;;
  linux) name="sharely-$version.deb" ;;
  linux-appimage) name="sharely-$version.AppImage" ;;
  *) echo "device must be android, windows, mac, linux or linux-appimage" >&2; exit 2 ;;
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
