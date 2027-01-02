#!/bin/bash
# Builds the app that calls, as try/call.apk.
set -e
cd "$(dirname "$0")"
tools="$(ls -d "$ANDROID_HOME"/build-tools/* | sort -V | tail -1)"
jar="$(ls -d "$ANDROID_HOME"/platforms/android-3[4-9]/android.jar | sort -V | head -1)"
out="$(mktemp -d)"
javac -source 11 -target 11 -Xlint:-options -cp "$jar" -d "$out" Call.java
"$tools/d8" --min-api 31 --lib "$jar" --output "$out" "$out"/test/call/*.class
"$tools/aapt2" link -I "$jar" --manifest AndroidManifest.xml -o "$out/raw.apk"
(cd "$out" && zip -q raw.apk classes.dex)
"$tools/zipalign" -f 4 "$out/raw.apk" "$out/call.apk"
keytool -genkey -keystore "$out/key" -storepass android -alias a -keypass android -keyalg RSA -validity 1000 -dname CN=Try
"$tools/apksigner" sign --ks "$out/key" --ks-pass pass:android --out ../call.apk "$out/call.apk"
