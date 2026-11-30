#!/usr/bin/env bash
set -euo pipefail

checks="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
sources="$checks/../../crates/solana_kit_native/android"
android_jar="${1:-${ANDROID_HOME:?Set ANDROID_HOME or pass the Android SDK android.jar path}/platforms/android-36/android.jar}"
scratch="$(mktemp -d)"
trap 'rm -rf "$scratch"' EXIT

kotlinc -Werror -classpath "$android_jar" "$sources"/*.kt -d "$scratch/android-wallet.jar"
printf '%s\n' 'PASS Kotlin compiles against the Android SDK'

kotlinc -Werror "$sources"/*.kt "$checks"/android/*.kt "$checks"/AndroidWalletPlatformChecks.kt \
  -include-runtime -d "$scratch/checks.jar"
java -jar "$scratch/checks.jar"
