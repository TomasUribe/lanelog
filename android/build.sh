#!/bin/bash
# Builds the Android app with openly licensed tools only: no Android SDK, NDK or Gradle needed.
# Needs: Rust, JDK 17 or newer, curl, zip, unzip, sha256sum, on Linux x86-64.
#   LANELOG_TOOLS  where downloads are kept   (default: target/android-tools)
#   LANELOG_KEYS   folder with the signing key (default: ~/.lanelog-signing, made on first use. Keep it safe:
#                  updates of an installed app must be signed with the same key)
set -euo pipefail
cd "$(dirname "$0")/.."
T=${LANELOG_TOOLS:-$PWD/target/android-tools}; K=${LANELOG_KEYS:-$HOME/.lanelog-signing}; O=$PWD/target/android
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
IFS=. read -r a b c <<<"$VERSION"; CODE=$((a * 10000 + b * 100 + c))
mkdir -p "$T"

fetch() { # file, sha256, address
    [ -f "$T/$1" ] || { echo "downloading $1"; curl -fL --retry 3 -sS -o "$T/$1.part" "$3"; mv "$T/$1.part" "$T/$1"; }
    echo "$2  $T/$1" | sha256sum -c --quiet
}
G=https://dl.google.com/dl/android/maven2/com/android/tools
fetch aapt2.jar fa1014cb1431622d292ef55ba870e75882ea19987bec541698b912f446a2d08f $G/build/aapt2/9.5.3-16666295/aapt2-9.5.3-16666295-linux.jar &
fetch r8.jar 1b6a1ae2e088c7821256c71e1e5df7b0d0b1e4ed397bede779bfe116754895ac $G/r8/9.6.3/r8-9.6.3.jar &
fetch apksig.jar 7ae2e5980c77d853e3513074ee7c822bbdcdcde1668889d17faa7fe8bc8aa821 $G/build/apksig/9.5.3/apksig-9.5.3.jar &
# Android 15 itself, built from the open source project for the Robolectric test tool
fetch android.jar 34ffc4b2ab328bb255d5e4752a20d50f815a739dbe4340b6819057b2f56cc132 https://repo1.maven.org/maven2/org/robolectric/android-all/15-robolectric-14663667-2/android-all-15-robolectric-14663667-2.jar &
for job in $(jobs -p); do wait "$job"; done
[ -x "$T/aapt2" ] || { unzip -qo "$T/aapt2.jar" aapt2 -d "$T"; chmod +x "$T/aapt2"; }

# keep the builder's folder names out of the app
export RUSTFLAGS="--remap-path-prefix=$PWD=. --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=cargo --remap-path-prefix=$HOME=home"
cargo build --release --lib --no-default-features --target wasm32-unknown-unknown
rm -rf "$O"; mkdir -p "$O"/{assets,gen,classes,dex,tools}
cp ui/* target/wasm32-unknown-unknown/release/lanelog.wasm "$O/assets"
"$T/aapt2" compile --dir android/res -o "$O/res.zip"
"$T/aapt2" link -I "$T/android.jar" --manifest android/AndroidManifest.xml --java "$O/gen" -A "$O/assets" -o "$O/base.apk" \
    --min-sdk-version 29 --target-sdk-version 34 --version-code "$CODE" --version-name "$VERSION" "$O/res.zip"
find android/src "$O/gen" -name '*.java' >"$O/sources"
javac -nowarn -source 11 -target 11 -XDstringConcat=inline -encoding UTF-8 -cp "$T/android.jar" -d "$O/classes" @"$O/sources" 2> >(grep -v 'system modules path\|^[0-9]* warning' >&2)
java -cp "$T/r8.jar" com.android.tools.r8.D8 --release --min-api 29 --lib "$T/android.jar" --output "$O/dex" $(find "$O/classes" -name '*.class')
(cd "$O/dex" && zip -q "$O/base.apk" classes.dex)

if [ ! -f "$K/key.p12" ]; then
    (umask 077; mkdir -p "$K"; head -c 24 /dev/urandom | base64 | tr -d '+/=' >"$K/password")
    keytool -genkeypair -storetype PKCS12 -keystore "$K/key.p12" -storepass:file "$K/password" -alias lanelog \
        -keyalg RSA -keysize 3072 -validity 12000 -dname "CN=LaneLog" 2>/dev/null
fi
javac -cp "$T/apksig.jar" -d "$O/tools" android/tools/Sign.java
java -cp "$T/apksig.jar:$O/tools" Sign "$K/key.p12" "$K/password" "$O/base.apk" "$O/lanelog-$VERSION.apk"
ls -l "$O/lanelog-$VERSION.apk"
